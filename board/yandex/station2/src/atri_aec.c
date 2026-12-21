/*
 * atri-aec.c - VQE capture front-end with acoustic echo cancellation for AtriOS.
 *
 * Pipeline (informed by yandexstation_2 CIRC_6_PLUS_1_R425 preset):
 *   arecord (hw:0,3, 48 kHz, 8ch S32_LE PDM mics)
 *     -> channels 0..7 (8 physical mics), 48 kHz LPF + decimate 48k -> 16k
 *     -> 4th-order 192 Hz Butterworth HPF per mic (kills DC/hum/rumble)
 *     -> per-channel VQE MicChooser; single health-selected omni capsule (HEALTHIEST)
 *     -> NLMS echo cancellation with double-talk protection
 *     -> STFT-Kalman echo suppression -> GTCRN (or fallback spectral BNR) -> AGC/limiter
 *     -> 16 kHz mono S16_LE on stdout
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

/* ---- Compile-time modular Audio/DSP feature switches (set by scripts/build_audio_dsp.sh) ---- */
#ifndef ATRIOS_CAP_DEV
#define ATRIOS_CAP_DEV "hw:0,3"
#endif
#ifndef ATRIOS_CAP_CH
#define ATRIOS_CAP_CH 8
#endif
#ifndef ATRIOS_VQE_MICS
#define ATRIOS_VQE_MICS 8
#endif
#ifndef ATRIOS_AEC_PBFDAF
#define ATRIOS_AEC_PBFDAF 1
#endif
#ifndef ATRIOS_AEC_NLMS
#define ATRIOS_AEC_NLMS 0
#endif
#ifndef ATRIOS_NS_GTCRN
#define ATRIOS_NS_GTCRN 1
#endif
#ifndef ATRIOS_NS_BNR
#define ATRIOS_NS_BNR 1
#endif
#ifndef ATRIOS_ENABLE_STFT_KALMAN
#define ATRIOS_ENABLE_STFT_KALMAN 1
#endif

#if ATRIOS_AEC_PBFDAF
#include "pbfdaf_aec.h"
#define ATRIOS_AEC_NAME "pbfdaf"
#elif ATRIOS_AEC_NLMS
#define ATRIOS_AEC_NAME "nlms"
#else
#define ATRIOS_AEC_NAME "none"
#endif

#if ATRIOS_NS_GTCRN
#include "gtcrn_ns.h"
#define ATRIOS_NS_NAME "gtcrn"
#else
#if ATRIOS_NS_BNR
#define ATRIOS_NS_NAME "bnr"
#else
#define ATRIOS_NS_NAME "none"
#endif
typedef struct {
    int enabled;
    int active;
    char mode[32];
    uint64_t hops;
    double infer_ms_last;
    double infer_ms_avg;
    double infer_ms_max;
    double rtf_avg;
    double rtf_max;
    double queue_ms;
    uint64_t deadline_misses;
    uint64_t fallback_events;
    long rss_kb;
} gtcrn_metrics_t;
static inline int gtcrn_ns_init(void) { return 0; }
static inline int gtcrn_ns_is_active(void) { return 0; }
static inline void gtcrn_ns_process_128(float *blk128) { (void)blk128; }
static inline void gtcrn_ns_get_metrics(gtcrn_metrics_t *out) {
    memset(out, 0, sizeof(*out));
    snprintf(out->mode, sizeof(out->mode), "%s", "disabled_compile_time");
}
static inline int gtcrn_ns_process_raw_file(const char *a, const char *b) {
    (void)a; (void)b;
    fprintf(stderr, "[gtcrn] not compiled into this board profile (ATRIOS_NS_GTCRN=0)\n");
    return 1;
}
static inline void gtcrn_ns_shutdown(void) {}
#endif

#define SR        16000
#define CAP_CH    ATRIOS_CAP_CH
#define VQE_MICS  ATRIOS_VQE_MICS
#define REF_DECIM 3                         /* 48 kHz playback ref -> 16 kHz */
#define CAP_DECIM 1                         /* native 16 kHz PDM mic capture (48 kHz locks PDM clock on S905X3) */
#define BLK       128                       /* mic samples (16 kHz) per iteration */
#define IN_BYTES  (BLK * CAP_DECIM * CAP_CH * 4)
#define OUT_BLK   512
#define TAPS      2048
#define HN        (TAPS + 8192)
#define ENV_HOP   160                       /* 10 ms */
#define MIC_HEALTH_RMS_RATIO 0.80f          /* documented Yandex detector threshold */
#define MIC_HEALTH_RMS_WINDOWS 25           /* documented Yandex detector persistence */
#define MIC_HEALTH_FRAME_SAMPLES 1024        /* 3072 @48kHz = 1024 @16kHz = 64 ms */
#define MIC_SWITCH_SCORE_DELTA 0.05f        /* local fallback; OEM preset value is opaque */
#define ENV_N     400                       /* 4 s of envelope history */
#define NR_HOPS   48                        /* 480 ms (7680 samples @ 16 kHz) */
#define MAXLAG    60                        /* 600 ms */
#define REF_SOCK  "/var/run/atrios/aec_ref.sock"
#define STAT_FILE "/var/run/atrios/aec.stat"
#define VQE_JSON  "/var/run/atrios/aec_vqe.json"
#define BARGE_FILE "/var/run/atrios/barge_in"
#define FFT_N     256
#define FFT_HALF  129
#define RING      (1 << 17)
#define RMASK     (RING - 1)

/* ---- Frequency-Domain STFT-Kalman Residual Echo Suppressor (256-pt FFT, 50% OLA) ---- */
static float g_noise_env = 40.0f;
static float g_snr_speech_db = 0.0f;
static int g_barge_active = 0;

#if ATRIOS_ENABLE_STFT_KALMAN
static float g_hann[FFT_N];
static float g_e_win[FFT_N];
static float g_r_win[FFT_N];
static float g_ola[BLK];
static float g_srr[FFT_HALF];
static float g_ser_re[FFT_HALF];
static float g_ser_im[FFT_HALF];
static float g_see[FFT_HALF];
static float g_noise_psd[FFT_HALF];
static float g_nr_bin_gain[FFT_HALF];
static int g_noise_psd_ready = 0;
static int g_barge_streak = 0;

static void init_stft(void) {
    for (int i = 0; i < FFT_N; i++) {
        g_hann[i] = 0.5f * (1.0f - cosf(2.0f * 3.14159265f * (float)i / (float)FFT_N));
    }
    for (int k = 0; k < FFT_HALF; k++) {
        g_srr[k] = 1e3f;
        g_ser_re[k] = 0.0f;
        g_ser_im[k] = 0.0f;
        g_see[k] = 1e3f;
        g_noise_psd[k] = 1e3f;
        g_nr_bin_gain[k] = 1.0f;
    }
}
#else
static void init_stft(void) {}
#endif

#if ATRIOS_ENABLE_STFT_KALMAN
static void fft256(float *re, float *im, int inv) {
    int j = 0;
    for (int i = 1; i < FFT_N; i++) {
        int bit = FFT_N >> 1;
        for (; j & bit; bit >>= 1) j ^= bit;
        j ^= bit;
        if (i < j) {
            float tr = re[i]; re[i] = re[j]; re[j] = tr;
            float ti = im[i]; im[i] = im[j]; im[j] = ti;
        }
    }
    for (int len = 2; len <= FFT_N; len <<= 1) {
        float ang = (inv ? 2.0f : -2.0f) * 3.14159265f / (float)len;
        float wlen_r = cosf(ang), wlen_i = sinf(ang);
        for (int i = 0; i < FFT_N; i += len) {
            float wr = 1.0f, wi = 0.0f;
            int half = len >> 1;
            for (int k = 0; k < half; k++) {
                int u = i + k, v = i + k + half;
                float vr = re[v] * wr - im[v] * wi;
                float vi = re[v] * wi + im[v] * wr;
                re[v] = re[u] - vr; im[v] = im[u] - vi;
                re[u] += vr;        im[u] += vi;
                float nwr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = nwr;
            }
        }
    }
    if (inv) {
        const float inv_n = 1.0f / (float)FFT_N;
        for (int i = 0; i < FFT_N; i++) {
            re[i] *= inv_n;
            im[i] *= inv_n;
        }
    }
}

static void stft_kalman_process_block(float *e_blk, const float *r_blk, int ref_active, int apply_bnr) {
    memmove(g_e_win, g_e_win + BLK, BLK * sizeof(float));
    memcpy(g_e_win + BLK, e_blk, BLK * sizeof(float));
    memmove(g_r_win, g_r_win + BLK, BLK * sizeof(float));
    memcpy(g_r_win + BLK, r_blk, BLK * sizeof(float));

    float ere[FFT_N], eim[FFT_N], rre[FFT_N], rim[FFT_N];
    for (int i = 0; i < FFT_N; i++) {
        ere[i] = g_e_win[i] * g_hann[i];
        eim[i] = 0.0f;
        rre[i] = g_r_win[i] * g_hann[i];
        rim[i] = 0.0f;
    }
    fft256(ere, eim, 0);
    fft256(rre, rim, 0);

    double block_power = 0.0;
    for (int i = 0; i < BLK; i++) block_power += (double)e_blk[i] * e_blk[i];
    float block_rms = sqrtf((float)(block_power / BLK));
    int speech_active = block_rms > fmaxf(g_noise_env * 1.45f + 15.0f, 55.0f);
    /* Keep the fallback noise estimate warm even while GTCRN owns BNR. */
    if (!speech_active && !g_noise_psd_ready) {
        for (int k = 0; k < FFT_HALF; k++) {
            g_noise_psd[k] = ere[k] * ere[k] + eim[k] * eim[k];
        }
        g_noise_psd_ready = 1;
    }

    /* Bins 5..54 correspond to ~312 Hz .. 3375 Hz (SberDevices speech band 300..3400 Hz) */
    double speech_p = 0.0, resid_p = 0.0;
    for (int k = 0; k < FFT_HALF; k++) {
        float pe = ere[k] * ere[k] + eim[k] * eim[k];
        float pr = rre[k] * rre[k] + rim[k] * rim[k];
        /* Complex cross spectrum E * conj(R); magnitude-only correlation makes
         * coherence approach 1 even for unrelated signals with similar levels. */
        float cross_re = ere[k] * rre[k] + eim[k] * rim[k];
        float cross_im = eim[k] * rre[k] - ere[k] * rim[k];
        g_see[k] = 0.82f * g_see[k] + 0.18f * pe;
        g_srr[k] = 0.82f * g_srr[k] + 0.18f * pr;
        g_ser_re[k] = 0.86f * g_ser_re[k] + 0.14f * cross_re;
        g_ser_im[k] = 0.86f * g_ser_im[k] + 0.14f * cross_im;

        float gain = 1.0f;
        if (ref_active && g_srr[k] > 500.0f) {
            float cross_power = g_ser_re[k] * g_ser_re[k] + g_ser_im[k] * g_ser_im[k];
            float coh = cross_power / (g_see[k] * g_srr[k] + 1.0f);
            if (coh > 1.0f) coh = 1.0f;
            /* Kalman-Wiener residual echo suppressor: preserves speech, crushes coherent echo */
            float echo_est = coh * g_see[k] * 1.15f;
            float clean_est = g_see[k] - echo_est;
            if (clean_est < 0.0f) clean_est = 0.0f;
            gain = (clean_est + 0.08f * g_see[k]) / (g_see[k] + 1.0f);
            if (gain < 0.14f) gain = 0.14f;
            if (gain > 1.0f) gain = 1.0f;
        }
        float clean_power = pe * gain * gain;
        if (!speech_active && g_noise_psd_ready) {
            float alpha = clean_power < g_noise_psd[k] ? 0.08f : 0.003f;
            g_noise_psd[k] += alpha * (clean_power - g_noise_psd[k]);
        }
        float noise_gain = 1.0f;
        if (apply_bnr && g_noise_psd_ready && clean_power > 1.0f) {
            /* Conservative spectral BNR: reduce the stationary noise floor
             * while keeping a nonzero floor for low-level speech components. */
            float subtraction = speech_active ? 0.70f : 1.10f;
            float power_gain = 1.0f - subtraction * g_noise_psd[k] / (clean_power + 1.0f);
            if (power_gain < 0.0f) power_gain = 0.0f;
            noise_gain = sqrtf(power_gain);
            if (noise_gain < 0.28f) noise_gain = 0.28f;
        }
        float gain_target = gain * noise_gain;
        float gain_rate = gain_target < g_nr_bin_gain[k] ? 0.45f : 0.18f;
        g_nr_bin_gain[k] += gain_rate * (gain_target - g_nr_bin_gain[k]);
        gain = g_nr_bin_gain[k];
        ere[k] *= gain;
        eim[k] *= gain;
        if (k > 0 && k < FFT_N / 2) {
            ere[FFT_N - k] = ere[k];
            eim[FFT_N - k] = -eim[k];
        }
        if (k >= 5 && k <= 54) {
            speech_p += (double)(ere[k] * ere[k] + eim[k] * eim[k]);
            resid_p += (double)(pr * 0.02f + 1.0f);
        }
    }
    fft256(ere, eim, 1);
    for (int i = 0; i < BLK; i++) {
        e_blk[i] = g_ola[i] + ere[i];
        g_ola[i] = ere[i + BLK];
    }

    /* Speech-band SNR & Barge-In VAD detector */
    float noise_p = (g_noise_env * g_noise_env) * 50.0f * (float)FFT_N + 1e4f;
    float snr_lin = (float)(speech_p / (noise_p + 1.0f));
    float snr_db = 10.0f * log10f(snr_lin + 0.01f);
    if (snr_db < -10.0f) snr_db = -10.0f;
    if (snr_db > 45.0f) snr_db = 45.0f;
    g_snr_speech_db = 0.85f * g_snr_speech_db + 0.15f * snr_db;

    if (ref_active && snr_lin > 4.2f && speech_p > resid_p * 0.25) {
        if (++g_barge_streak >= 4) {
            if (!g_barge_active) {
                g_barge_active = 1;
                FILE *bf = fopen(BARGE_FILE, "w");
                if (bf) { fprintf(bf, "%ld\n", (long)time(NULL)); fclose(bf); }
            }
        }
    } else {
        if (g_barge_streak > 0) g_barge_streak--;
        if (g_barge_streak == 0) g_barge_active = 0;
    }
}
#endif

/* ---- VQE mic array state (CIRC_6_PLUS_1_R425) ---- */
typedef struct {
    float z1, z2;
} biquad_t;

static inline float biquad_hpf192(biquad_t *q, float x) {
    /* 2nd-order Butterworth HPF @ fc=192 Hz, fs=16000 Hz */
    const float b0 = 0.948213f, b1 = -1.896426f, b2 = 0.948213f;
    const float a1 = -1.893780f, a2 = 0.899072f;
    float y = b0 * x + q->z1;
    q->z1 = b1 * x - a1 * y + q->z2;
    q->z2 = b2 * x - a2 * y;
    return y;
}

static float g_lp48[VQE_MICS];
static biquad_t g_hpf[VQE_MICS][2];
static float g_lp34[VQE_MICS];
static double g_msq_acc[VQE_MICS];
static float g_m_ema[VQE_MICS];
static float g_m_noise[VQE_MICS];
static float g_m_health[VQE_MICS];
static float g_m_echo_corr[VQE_MICS];
static double g_m_ref_cross[VQE_MICS];
static double g_m_ref_energy[VQE_MICS];
static double g_ref_energy;
static double g_m_health_sq[VQE_MICS];
static unsigned int g_m_health_samples;
static uint8_t g_m_weak_rms_windows[VQE_MICS];
static int g_mic_pending = -1;
static unsigned int g_mic_pending_windows = 0;
static int g_mic_xfade_from = 0;
static unsigned int g_mic_xfade_remaining = 0;
static int g_best_mic = 0;

/* Median across the array is robust to one failed or unusually loud capsule. */
static float mic_median(const float *values) {
    float sorted[VQE_MICS];
    for (int i = 0; i < VQE_MICS; i++) {
        float value = values[i];
        int j = i;
        while (j > 0 && sorted[j - 1] > value) {
            sorted[j] = sorted[j - 1];
            j--;
        }
        sorted[j] = value;
    }
    return sorted[VQE_MICS / 2];
}

/* ---- BNR + speech AGC state ---- */
static float g_nr_hist[NR_HOPS];
static int g_nr_idx = 0, g_nr_fill = 0;
static double g_post_acc = 0.0;
static float g_sig_env = 0.0f;
static float g_nr_gain = 1.0f;
static float g_agc_gain = 1.0f;

static volatile sig_atomic_t g_stop = 0;
static pid_t g_child = -1;

static void on_sig(int s) {
    (void)s;
    g_stop = 1;
    if (g_child > 0) kill(g_child, SIGTERM);
}

static struct timespec g_t0;
static long now_pos(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    double dt = (double)(t.tv_sec - g_t0.tv_sec) + (double)(t.tv_nsec - g_t0.tv_nsec) * 1e-9;
    return (long)(dt * SR);
}

/* ---- reference timeline ---- */
static int16_t g_ring[RING];
static long g_wp = 0;               /* next write position (absolute samples) */
static long g_ref_last_pos = -1;    /* monotonic pos of last received ref packet */
static float g_racc = 0.f;
static int g_rcnt = 0;

/* ---- OpenStation RenderAlignment: align playback ref to mic acoustic echo lag ---- */
#define RA_MASK      8191
#define RA_WINDOW    480    /* 30 ms @ 16 kHz */
#define RA_MAX_LAG   (16 * 320) /* 320 ms max search */
#define RA_HEADROOM  (16 * 12)  /* 12 ms safety headroom so causal AEC stays stable */
#define RA_BINS      (RA_WINDOW / 4)
#define RA_EXPIRY    (16 * 2500 - RA_MAX_LAG - RA_WINDOW - 160)

static float g_ra_render[RA_MASK + 1];
static float g_ra_cap[512];
static size_t g_ra_pos = 0, g_ra_valid = 0, g_ra_hop = 0, g_ra_live = 0, g_ra_shift = 0;
static int g_ra_cand = -1, g_ra_locked = -1, g_ra_stable = 0;

static void ra_reset(void) {
    g_ra_pos = g_ra_valid = g_ra_hop = g_ra_live = g_ra_shift = 0;
    g_ra_cand = g_ra_locked = -1;
    g_ra_stable = 0;
}

static float ra_fine_score(size_t lag) {
    float dot = 0.0f, xx = 0.0f, yy = 0.0f;
    for (int i = -(int)RA_WINDOW; i < 0; i++) {
        size_t ci = (g_ra_pos + (size_t)i) & 511u;
        size_t cp = (g_ra_pos + (size_t)(i - 1)) & 511u;
        size_t ri = (g_ra_pos + (size_t)i - lag) & RA_MASK;
        size_t rp = (g_ra_pos + (size_t)(i - 1) - lag) & RA_MASK;
        float x = g_ra_cap[ci] - 0.9f * g_ra_cap[cp];
        float y = g_ra_render[ri] - 0.9f * g_ra_render[rp];
        dot += x * y;
        xx += x * x;
        yy += y * y;
    }
    if (xx < (float)(9 * RA_WINDOW) || yy < (float)(100 * RA_WINDOW)) return 0.0f;
    return fabsf(dot) / sqrtf(xx * yy);
}

static void ra_estimate(void) {
    if (g_ra_locked >= 0 && ra_fine_score((size_t)g_ra_locked) > 0.38f) {
        g_ra_cand = -1;
        return;
    }
    size_t max_dist = (g_ra_valid - RA_WINDOW - 4);
    if (max_dist > RA_MAX_LAG) max_dist = RA_MAX_LAG;
    size_t dist = max_dist / 4;
    float x[RA_BINS];
    static float y[RA_BINS + RA_MAX_LAG / 4];
    float xx = 0.0f;
    for (size_t i = 0; i < RA_BINS; i++) {
        float acc = 0.0f;
        int base = -(int)RA_WINDOW + (int)(4 * i);
        for (int j = 0; j < 4; j++) {
            size_t idx = (g_ra_pos + (size_t)(base + j)) & 511u;
            size_t prv = (g_ra_pos + (size_t)(base + j - 4)) & 511u;
            acc += g_ra_cap[idx] - 0.9f * g_ra_cap[prv];
        }
        x[i] = acc * 0.25f;
        xx += x[i] * x[i];
    }
    if (xx < (float)(RA_BINS * 9)) { g_ra_cand = -1; return; }
    size_t ylen = RA_BINS + dist;
    for (size_t i = 0; i < ylen; i++) {
        float acc = 0.0f;
        int base = -(int)RA_WINDOW + 4 * ((int)i - (int)dist);
        for (int j = 0; j < 4; j++) {
            size_t idx = (g_ra_pos + (size_t)(base + j)) & RA_MASK;
            size_t prv = (g_ra_pos + (size_t)(base + j - 4)) & RA_MASK;
            acc += g_ra_render[idx] - 0.9f * g_ra_render[prv];
        }
        y[i] = acc * 0.25f;
    }
    float best = 0.0f, other = 0.0f;
    int lag = -1;
    double yy = 0.0;
    for (size_t j = 0; j < RA_BINS; j++) {
        double v = (double)y[dist + j];
        yy += v * v;
    }
    for (size_t d = 0; d <= dist; d++) {
        size_t b = dist - d;
        if (d > 0) {
            double v0 = (double)y[b];
            double vb = (double)y[b + RA_BINS];
            yy += v0 * v0 - vb * vb;
        }
        if (yy < (double)(RA_BINS * 100)) continue;
        float xy = 0.0f;
        for (size_t j = 0; j < RA_BINS; j++) xy += x[j] * y[b + j];
        float score = (xy * xy) / (xx * (float)yy);
        int cur_lag = (int)(4 * d);
        if (score > best) {
            if (cur_lag - lag > 32) other = best;
            best = score;
            lag = cur_lag;
        } else if (cur_lag - lag > 32 && score > other) {
            other = score;
        }
    }
    if (best < 0.25f || other > best * 0.94f || lag < 0) { g_ra_cand = -1; return; }
    int lo = lag - 4; if (lo < 0) lo = 0;
    int hi = lag + 4; if (hi > (int)(4 * dist)) hi = (int)(4 * dist);
    float peak = 0.0f;
    int chosen = lag;
    for (int d = lo; d <= hi; d++) {
        float s = ra_fine_score((size_t)d);
        if (s > peak) { peak = s; chosen = d; }
    }
    if (peak < 0.44f || (g_ra_locked >= 0 && abs(chosen - g_ra_locked) < 32)) {
        g_ra_cand = -1;
        return;
    }
    if (g_ra_cand >= 0 && abs(chosen - g_ra_cand) <= 4) {
        g_ra_locked = chosen;
        g_ra_stable = 0;
        g_ra_shift = (chosen > RA_HEADROOM) ? (size_t)(chosen - RA_HEADROOM) : 0;
        g_ra_cand = -1;
    } else {
        g_ra_cand = chosen;
    }
}

static float ra_align_sample(float mic_s16, float ref_s16) {
    if (fabsf(ref_s16) > 4.0f) g_ra_live = 16 * 2500;
    if (g_ra_live == 0) {
        if (g_ra_valid > 0) ra_reset();
        return ref_s16;
    }
    g_ra_live--;
    g_ra_render[g_ra_pos & RA_MASK] = ref_s16;
    g_ra_cap[g_ra_pos & 511u] = mic_s16;
    float out = (g_ra_valid >= g_ra_shift)
        ? g_ra_render[(g_ra_pos - g_ra_shift) & RA_MASK]
        : 0.0f;
    g_ra_pos = (g_ra_pos + 1) & RA_MASK;
    if (g_ra_valid < RA_MASK) g_ra_valid++;
    if (++g_ra_hop == 320) {
        g_ra_hop = 0;
        if (g_ra_live > RA_EXPIRY && g_ra_valid >= RA_WINDOW + 4) {
            if (g_ra_stable < 10) g_ra_stable++;
            ra_estimate();
        } else {
            g_ra_cand = -1;
            g_ra_stable = 0;
        }
    }
    return out;
}

static int ra_delay_ms(void) {
    return (g_ra_locked >= 0) ? ((g_ra_locked + 8) / 16) : 0;
}

static void ref_drain(int fd) {
    static uint8_t buf[65536];
    for (;;) {
        ssize_t n = recv(fd, buf, sizeof(buf), MSG_DONTWAIT);
        if (n <= 0) break;
        long np = now_pos();
        /* Only resync g_wp after a genuine silence gap (> 1.5s) or huge overflow (> 3s).
         * Never wipe buffered playback bursts (ALSA/pipe pre-fill is normally 100..600 ms). */
        if (g_ref_last_pos < 0 || np - g_ref_last_pos > 16000 || g_wp < np - 8000 || g_wp > np + 16000) {
            long from = g_wp, to = np;
            if (to - from > RING) from = to - RING;
            if (from < 0) from = 0;
            for (long q = from; q < to; q++) g_ring[q & RMASK] = 0;
            g_wp = np;
            g_racc = 0.f;
            g_rcnt = 0;
        }
        g_ref_last_pos = np;
        const int16_t *s = (const int16_t *)buf;
        size_t frames = (size_t)n / 4;
        for (size_t i = 0; i < frames; i++) {
            g_racc += 0.5f * ((float)s[i * 2] + (float)s[i * 2 + 1]);
            if (++g_rcnt == REF_DECIM) {
                g_ring[g_wp & RMASK] = (int16_t)(g_racc / (float)REF_DECIM);
                g_wp++;
                g_racc = 0.f;
                g_rcnt = 0;
            }
        }
    }
}

/* ---- NLMS ---- */
static float g_h[HN];
static float g_w[TAPS];
static int g_p = TAPS;
static double g_en = 0.0;
static long g_delay = 0;            /* bulk delay in samples */

#if ATRIOS_AEC_NLMS
static inline float dotp(const float *a, const float *b, int n) {
    float s0 = 0.f, s1 = 0.f, s2 = 0.f, s3 = 0.f;
    for (int i = 0; i < n; i += 4) {
        s0 += a[i] * b[i];
        s1 += a[i + 1] * b[i + 1];
        s2 += a[i + 2] * b[i + 2];
        s3 += a[i + 3] * b[i + 3];
    }
    return (s0 + s1) + (s2 + s3);
}
#endif

/* ---- bulk delay estimation from envelopes ---- */
static float g_menv[ENV_N], g_renv[ENV_N];
static int g_ei = 0, g_ecount = 0;
static double g_macc = 0, g_racc_env = 0;
static int g_ecnt = 0;

static void estimate_delay(void) {
    int n = g_ecount < ENV_N ? g_ecount : ENV_N;
    if (n < 100) return;
    static float m[ENV_N], r[ENV_N];
    for (int i = 0; i < n; i++) {
        int idx = (g_ei - n + i + ENV_N * 2) % ENV_N;
        m[i] = g_menv[idx];
        r[i] = g_renv[idx];
    }
    double mm = 0, rm = 0;
    for (int i = 0; i < n; i++) { mm += m[i]; rm += r[i]; }
    mm /= n; rm /= n;
    if (rm < 15.0) return;                   /* reference basically silent */
    double rvar = 0, mvar = 0;
    for (int i = 0; i < n; i++) {
        rvar += (r[i] - rm) * (r[i] - rm);
        mvar += (m[i] - mm) * (m[i] - mm);
    }
    if (rvar < 1e-3 || mvar < 1e-3) return;
    double best = -1.0, second = -1.0;
    int best_lag = 0;
    for (int lag = 0; lag <= MAXLAG; lag++) {
        double s = 0;
        for (int i = lag; i < n; i++) s += (m[i] - mm) * (r[i - lag] - rm);
        double c = s / sqrt(rvar * mvar);
        if (c > best) {
            if (abs(lag - best_lag) > 2) second = best;
            best = c;
            best_lag = lag;
        } else if (abs(lag - best_lag) > 2 && c > second) {
            second = c;
        }
    }
    /* Need a clear, unambiguous peak, confirmed twice in a row. */
    static int pend_lag = -1;
    if (best < 0.40 || best - second < 0.08) { pend_lag = -1; return; }
    if (pend_lag < 0 || abs(pend_lag - best_lag) > 1) { pend_lag = best_lag; return; }
    pend_lag = best_lag;
    long nd = (long)best_lag * ENV_HOP - 320;
    if (nd < 0) nd = 0;
    if (labs(nd - g_delay) > 480) {
        g_delay = nd;
        memset(g_w, 0, sizeof(g_w));
#if ATRIOS_AEC_PBFDAF
        pbfdaf_reset_weights();
#endif
    }
}

static int g_vqe_active = 0;

static void write_stat(double ratio_db, int active) {
    long lag_ms = g_delay * 1000 / SR;
    gtcrn_metrics_t gm;
    gtcrn_ns_get_metrics(&gm);
    FILE *f = fopen(STAT_FILE ".tmp", "w");
    if (f) {
        fprintf(f,
                "delay_ms=%ld\nreduction_db=%.1f\nref_active=%d\n"
                "gtcrn_enabled=%d\ngtcrn_active=%d\ngtcrn_mode=%s\n"
                "gtcrn_hops=%llu\ngtcrn_infer_ms_avg=%.3f\ngtcrn_infer_ms_max=%.3f\n"
                "gtcrn_rtf_avg=%.4f\ngtcrn_queue_ms=%.2f\ngtcrn_deadline_misses=%llu\ngtcrn_rss_kb=%ld\n",
                lag_ms, ratio_db, active,
                gm.enabled, gm.active, gm.mode,
                (unsigned long long)gm.hops, gm.infer_ms_avg, gm.infer_ms_max,
                gm.rtf_avg, gm.queue_ms, (unsigned long long)gm.deadline_misses, gm.rss_kb);
        fclose(f);
        rename(STAT_FILE ".tmp", STAT_FILE);
    }
    FILE *jf = fopen(VQE_JSON ".tmp", "w");
    if (jf) {
        fprintf(jf,
                "{\"erle_db\":%.1f,\"snr_db\":%.1f,\"lag_ms\":%ld,\"align_ms\":%d,\"best_mic\":%d,\"barge_in\":%s,\"ref_active\":%s,"
                "\"modules\":{\"dev\":\"%s\",\"ch\":%d,\"mics\":%d,\"aec\":\"%s\",\"ns\":\"%s\",\"kalman\":%s},"
                "\"gtcrn\":{\"enabled\":%s,\"active\":%s,\"mode\":\"%s\",\"hops\":%llu,"
                "\"infer_ms_last\":%.3f,\"infer_ms_avg\":%.3f,\"infer_ms_max\":%.3f,"
                "\"rtf_avg\":%.4f,\"rtf_max\":%.4f,\"queue_ms\":%.2f,\"deadline_misses\":%llu,\"rss_kb\":%ld},"
                "\"mic_chooser\":{\"mode\":\"HEALTHIEST\",\"selected\":%d,\"health_model\":\"atri_local_proxy\","
                "\"actual_yandex_confidence\":false,\"broken_mic_rms_ratio_threshold\":%.2f,"
                "\"broken_mic_windows\":%u,\"rms_window_samples\":%u,\"switch_score_delta\":%.2f,\"health\":[",
                ratio_db, g_snr_speech_db, lag_ms, ra_delay_ms(), g_best_mic,
                g_barge_active ? "true" : "false",
                active ? "true" : "false",
                ATRIOS_CAP_DEV, CAP_CH, VQE_MICS, g_vqe_active ? "yandex_vqe" : ATRIOS_AEC_NAME, g_vqe_active ? "stereo_kalman" : ATRIOS_NS_NAME,
                ATRIOS_ENABLE_STFT_KALMAN ? "true" : "false",
                gm.enabled ? "true" : "false",
                gm.active ? "true" : "false",
                gm.mode,
                (unsigned long long)gm.hops,
                gm.infer_ms_last, gm.infer_ms_avg, gm.infer_ms_max,
                gm.rtf_avg, gm.rtf_max, gm.queue_ms,
                (unsigned long long)gm.deadline_misses, gm.rss_kb,
                g_best_mic, MIC_HEALTH_RMS_RATIO, MIC_HEALTH_RMS_WINDOWS, MIC_HEALTH_FRAME_SAMPLES, MIC_SWITCH_SCORE_DELTA);
        for (int m = 0; m < VQE_MICS; m++) {
            fprintf(jf, "%s%.1f", m ? "," : "", g_m_health[m]);
        }
        fprintf(jf, "],\"echo_correlation\":[");
        for (int m = 0; m < VQE_MICS; m++) {
            fprintf(jf, "%s%.3f", m ? "," : "", g_m_echo_corr[m]);
        }
        fprintf(jf, "],\"weak_rms_windows\":[");
        for (int m = 0; m < VQE_MICS; m++) {
            fprintf(jf, "%s%u", m ? "," : "", (unsigned int)g_m_weak_rms_windows[m]);
        }
        fprintf(jf, "]}}\n");
        fclose(jf);
        rename(VQE_JSON ".tmp", VQE_JSON);
    }
}


#define OEM_VQE_HOST_BIN "/usr/lib/atrios/atri-vqe-host"
#define OEM_VQE_LIB_PATH "/usr/lib/atrios/android-runtime/libyandex_vqe.so"
#define OEM_VQE_MICS     7
#define OEM_VQE_FRAME    1024

static pid_t g_vqe_child = -1;
static int g_vqe_in_fd = -1;
static int g_vqe_out_fd = -1;

static int vqe_write_all(int fd, const void *buf, size_t len) {
    const uint8_t *p = (const uint8_t *)buf;
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n <= 0) return -1;
        p += (size_t)n;
        len -= (size_t)n;
    }
    return 0;
}

static int vqe_read_exact(int fd, void *buf, size_t len) {
    uint8_t *p = (uint8_t *)buf;
    while (len > 0) {
        ssize_t n = read(fd, p, len);
        if (n <= 0) return -1;
        p += (size_t)n;
        len -= (size_t)n;
    }
    return 0;
}

static void stop_vqe_host(void) {
    if (g_vqe_in_fd >= 0) { close(g_vqe_in_fd); g_vqe_in_fd = -1; }
    if (g_vqe_out_fd >= 0) { close(g_vqe_out_fd); g_vqe_out_fd = -1; }
    if (g_vqe_child > 0) {
        kill(g_vqe_child, SIGTERM);
        waitpid(g_vqe_child, NULL, 0);
        g_vqe_child = -1;
    }
    g_vqe_active = 0;
}

static int spawn_vqe_host(void) {
    if (VQE_MICS < OEM_VQE_MICS) return -1;
    if (access(OEM_VQE_HOST_BIN, X_OK) != 0 || access(OEM_VQE_LIB_PATH, R_OK) != 0) {
        return -1;
    }
    int to_child[2], from_child[2];
    if (pipe(to_child) < 0) return -1;
    if (pipe(from_child) < 0) {
        close(to_child[0]); close(to_child[1]);
        return -1;
    }
    pid_t pid = fork();
    if (pid < 0) {
        close(to_child[0]); close(to_child[1]);
        close(from_child[0]); close(from_child[1]);
        return -1;
    }
    if (pid == 0) {
        dup2(to_child[0], 0);
        dup2(from_child[1], 1);
        close(to_child[0]); close(to_child[1]);
        close(from_child[0]); close(from_child[1]);
        setenv("LD_LIBRARY_PATH", "/usr/lib/atrios/android-runtime", 1);
        execl(OEM_VQE_HOST_BIN, "atri-vqe-host", (char *)NULL);
        _exit(127);
    }
    close(to_child[0]);
    close(from_child[1]);
    char ready[6];
    if (vqe_read_exact(from_child[0], ready, 6) != 0 || memcmp(ready, "READY\n", 6) != 0) {
        close(to_child[1]);
        close(from_child[0]);
        kill(pid, SIGTERM);
        waitpid(pid, NULL, 0);
        return -1;
    }
    g_vqe_child = pid;
    g_vqe_in_fd = to_child[1];
    g_vqe_out_fd = from_child[0];
    g_vqe_active = 1;
    fprintf(stderr, "atri-aec: OEM Yandex VQE active (yandexstation_2_rev1, 7ch CIRC_6_PLUS_1_R425)\n");
    return 0;
}

static int spawn_arecord(void) {
    int pfd[2];
    if (pipe(pfd) < 0) return -1;
    pid_t pid = fork();
    if (pid < 0) return -1;
    if (pid == 0) {
        dup2(pfd[1], 1);
        close(pfd[0]);
        close(pfd[1]);
        char ch_str[8];
        snprintf(ch_str, sizeof(ch_str), "%d", CAP_CH);
        execlp("arecord", "arecord", "-q", "-D", ATRIOS_CAP_DEV, "-t", "raw", "-f", "S32_LE",
               "-r", "16000", "-c", ch_str, (char *)NULL);
        _exit(127);
    }
    close(pfd[1]);
    g_child = pid;
    return pfd[0];
}

int main(int argc, char **argv) {
    if (argc == 2 && strcmp(argv[1], "--modules") == 0) {
        printf("{\"dev\":\"%s\",\"ch\":%d,\"mics\":%d,\"aec\":\"%s\",\"ns\":\"%s\",\"kalman\":%s}\n",
               ATRIOS_CAP_DEV, CAP_CH, VQE_MICS, ATRIOS_AEC_NAME, ATRIOS_NS_NAME,
               ATRIOS_ENABLE_STFT_KALMAN ? "true" : "false");
        return 0;
    }
    if (argc == 4 && strcmp(argv[1], "--gtcrn-file") == 0) {
        return gtcrn_ns_process_raw_file(argv[2], argv[3]);
    }
    int dual_vqe = (argc >= 2 && strcmp(argv[1], "--dual-vqe") == 0);
    int live_test_sec = 0;
    FILE *lt_raw = NULL, *lt_clean = NULL, *lt_ref = NULL;
    if (argc >= 5 && strcmp(argv[1], "--live-test") == 0) {
        live_test_sec = atoi(argv[2]);
        if (live_test_sec < 1 || live_test_sec > 60) live_test_sec = 10;
        lt_raw = fopen(argv[3], "wb");
        lt_clean = fopen(argv[4], "wb");
        if (argc >= 6) lt_ref = fopen(argv[5], "wb");
        if (!lt_raw || !lt_clean) {
            perror("fopen --live-test");
            return 1;
        }
    }
    int use_stdin = (argc > 1 && strcmp(argv[1], "--stdin") == 0);
    init_stft();
#if ATRIOS_AEC_PBFDAF
    pbfdaf_init();
#endif
    gtcrn_ns_init();
    signal(SIGTERM, on_sig);
    signal(SIGINT, on_sig);
    signal(SIGPIPE, SIG_DFL);
    clock_gettime(CLOCK_MONOTONIC, &g_t0);

    for (int m = 0; m < VQE_MICS; m++) {
        g_m_noise[m] = 30.0f;
        g_m_health[m] = 50.0f;
    }
    for (int i = 0; i < NR_HOPS; i++) g_nr_hist[i] = 40.0f;

    int rs = -1;
    if (!use_stdin) {
        mkdir("/var/run/atrios", 0755);
        unlink(REF_SOCK);
        rs = socket(AF_UNIX, SOCK_DGRAM, 0);
        if (rs >= 0) {
            struct sockaddr_un a;
            memset(&a, 0, sizeof(a));
            a.sun_family = AF_UNIX;
            snprintf(a.sun_path, sizeof(a.sun_path), "%s", REF_SOCK);
            int rb = 1 << 20;
            setsockopt(rs, SOL_SOCKET, SO_RCVBUF, &rb, sizeof(rb));
            if (bind(rs, (struct sockaddr *)&a, sizeof(a)) < 0) {
                close(rs);
                rs = -1;
            } else {
                chmod(REF_SOCK, 0600);
            }
        }
    }

    int afd = use_stdin ? 0 : spawn_arecord();
    if (afd < 0) return 1;
    if (!use_stdin && !lt_clean) { spawn_vqe_host(); }

    g_wp = now_pos();
    long mp = now_pos();
    static uint8_t inbuf[IN_BYTES];
    static int16_t outbuf[OUT_BLK];
    static int16_t outbuf_dual[OUT_BLK * 2];
    static float vqe_mics_buf[OEM_VQE_FRAME * OEM_VQE_MICS];
    static float vqe_ref_buf[OEM_VQE_FRAME];
    static int16_t vqe_dual_out[OEM_VQE_FRAME * 2];
    static int16_t vqe_mono_out[OEM_VQE_FRAME];
    int vqe_pos = 0;
    int outn = 0;
    double pw_in = 0, pw_out = 0;
    int stat_cnt = 0, ref_active_cnt = 0;
    int mic_ref_window_active = 0;
    long live_test_samples = (long)live_test_sec * SR;
    long live_done = 0;

    while (!g_stop) {
        if (live_test_sec > 0 && live_done >= live_test_samples) break;
        size_t got = 0;
        while (got < IN_BYTES) {
            ssize_t n = read(afd, inbuf + got, IN_BYTES - got);
            if (n <= 0) { g_stop = 1; break; }
            got += (size_t)n;
        }
        if (got < IN_BYTES) break;
        if (rs >= 0) ref_drain(rs);

        long np = now_pos();
        if (g_vqe_active) {
            const int32_t *in32 = (const int32_t *)inbuf;
            if (mp < np - SR / 2 || mp > np + SR / 2) mp = np;
            for (int i = 0; i < BLK; i++) {
                const int32_t *fr = in32 + i * CAP_DECIM * CAP_CH;
                for (int m = 0; m < OEM_VQE_MICS; m++) {
                    float d_acc = 0.0f;
                    for (int d = 0; d < CAP_DECIM; d++) {
                        /* Match OEM mixer_paths.xml PDM HCIC shift gain = 2 (+12 dB = 4x) */
                        float raw_s = (float)fr[d * CAP_CH + m] * (40.0f / (16384.0f * 32768.0f));
                        g_lp48[m] += 0.55f * (raw_s - g_lp48[m]);
                        d_acc += g_lp48[m];
                    }
                    /* Strip Amlogic PDM DC offset BEFORE clamping to [-1, 1], otherwise
                     * the +20M..+1.69B hardware DC rails saturate all 7 mics to +1.0f DC
                     * and libyandex_vqe.so outputs pure zeros! */
                    float x = biquad_hpf192(&g_hpf[m][0], d_acc / (float)CAP_DECIM);
                    x = biquad_hpf192(&g_hpf[m][1], x);
                    if (x > 1.0f) x = 1.0f;
                    if (x < -1.0f) x = -1.0f;
                    vqe_mics_buf[vqe_pos * OEM_VQE_MICS + m] = x;
                }
                float r = 0.0f;
                if (mp >= 0 && mp < g_wp && mp > g_wp - RING) {
                    r = (float)g_ring[mp & RMASK] * (1.0f / 32768.0f);
                }
                {
                    float r_aligned = ra_align_sample(vqe_mics_buf[vqe_pos * OEM_VQE_MICS] * 32768.0f, r * 32768.0f) * (1.0f / 32768.0f);
                    r = r_aligned;
                }
                if (fabsf(r) > 0.001f) ref_active_cnt++;
                vqe_ref_buf[vqe_pos] = r;
                mp++;
                vqe_pos++;
                if (vqe_pos == OEM_VQE_FRAME) {
                    if (vqe_write_all(g_vqe_in_fd, vqe_mics_buf, sizeof(vqe_mics_buf)) != 0 ||
                        vqe_write_all(g_vqe_in_fd, vqe_ref_buf, sizeof(vqe_ref_buf)) != 0 ||
                        vqe_read_exact(g_vqe_out_fd, vqe_dual_out, sizeof(vqe_dual_out)) != 0) {
                        fprintf(stderr, "atri-aec: OEM Yandex VQE host exited, falling back to local PBFDAF\n");
                        stop_vqe_host();
                        vqe_pos = 0;
                        break;
                    }
                    if (dual_vqe) {
                        fwrite(vqe_dual_out, 2, OEM_VQE_FRAME * 2, stdout);
                    } else {
                        for (int k = 0; k < OEM_VQE_FRAME; k++) {
                            vqe_mono_out[k] = vqe_dual_out[k * 2];
                        }
                        fwrite(vqe_mono_out, 2, OEM_VQE_FRAME, stdout);
                    }
                    fflush(stdout);
                    for (int k = 0; k < OEM_VQE_FRAME; k++) {
                        float iv = vqe_mics_buf[k * OEM_VQE_MICS] * 32768.0f;
                        float ov = (float)vqe_dual_out[k * 2];
                        pw_in += (double)iv * iv;
                        pw_out += (double)ov * ov;
                    }
                    vqe_pos = 0;
                }
            }
            if (g_vqe_active) {
                stat_cnt += BLK;
                if (!use_stdin && stat_cnt >= SR / 2) {
                    double db = 0.0;
                    if (pw_out > 1.0 && pw_in > 1.0) db = 10.0 * log10(pw_in / pw_out);
                    write_stat(db, ref_active_cnt > (SR / 8));
                    pw_in = pw_out = 0.0;
                    stat_cnt = 0;
                    ref_active_cnt = 0;
                }
                continue;
            }
        }

        if (labs(mp - np) > 3200) mp = np;

        const int32_t *in = (const int32_t *)inbuf;
        float blk_e[BLK], blk_r[BLK], blk_mic[BLK];
        int blk_ref_active = 0;
        for (int i = 0; i < BLK; i++) {
            const int32_t *fr = in + i * CAP_DECIM * CAP_CH;
            float s16[VQE_MICS];
            for (int m = 0; m < VQE_MICS; m++) {
                float d_acc = 0.0f;
                for (int d = 0; d < CAP_DECIM; d++) {
                    float raw_s = (float)fr[d * CAP_CH + m] * (10.0f / 16384.0f);
                    g_lp48[m] += 0.55f * (raw_s - g_lp48[m]);
                    d_acc += g_lp48[m];
                }
                float x16 = biquad_hpf192(&g_hpf[m][0], d_acc / (float)CAP_DECIM);
                x16 = biquad_hpf192(&g_hpf[m][1], x16);
                s16[m] = x16;
                /* Speech-band (~192..3400 Hz) energy per mic for proximity speech detection */
                g_lp34[m] += 0.58f * (x16 - g_lp34[m]);
                g_msq_acc[m] += (double)g_lp34[m] * g_lp34[m];
                g_m_health_sq[m] += (double)s16[m] * s16[m];
            }
            if (++g_m_health_samples >= MIC_HEALTH_FRAME_SAMPLES) {
                float health_level[VQE_MICS];
                for (int m = 0; m < VQE_MICS; m++) {
                    health_level[m] = sqrtf((float)(g_m_health_sq[m] / MIC_HEALTH_FRAME_SAMPLES));
                    g_m_health_sq[m] = 0.0;
                }
                float health_median = mic_median(health_level);
                float health_noise_median = mic_median(g_m_noise);
                int health_scene_active =
                    health_median > fmaxf(45.0f, health_noise_median * 1.4f);
                for (int m = 0; m < VQE_MICS; m++) {
                    if (health_scene_active && health_median > 1.0f &&
                        health_level[m] < health_median * MIC_HEALTH_RMS_RATIO) {
                        if (g_m_weak_rms_windows[m] < MIC_HEALTH_RMS_WINDOWS) {
                            g_m_weak_rms_windows[m]++;
                        }
                    } else {
                        g_m_weak_rms_windows[m] = 0;
                    }
                }
                g_m_health_samples = 0;
            }
            /* HEALTHIEST omni path: use one calibrated capsule, never sum
             * spatially separated channels without delay calibration. Crossfade
             * one 10 ms window after a health-driven switch to avoid clicks. */
            float mic = s16[g_best_mic];
            if (g_mic_xfade_remaining > 0) {
                float progress = 1.0f - (float)g_mic_xfade_remaining / (float)ENV_HOP;
                mic = s16[g_mic_xfade_from] * (1.0f - progress) + mic * progress;
                g_mic_xfade_remaining--;
            }

            long q = mp - g_delay;
            float r = 0.f;
            if (q >= 0 && q < g_wp && q > g_wp - RING) r = (float)g_ring[q & RMASK];
            float rraw = 0.f;
            if (mp >= 0 && mp < g_wp && mp > g_wp - RING) rraw = (float)g_ring[mp & RMASK];
            g_ref_energy += (double)r * r;
            for (int m = 0; m < VQE_MICS; m++) {
                g_m_ref_cross[m] += (double)s16[m] * r;
                g_m_ref_energy[m] += (double)s16[m] * s16[m];
            }

            if (g_p >= HN) {
                memmove(g_h, g_h + g_p - TAPS, TAPS * sizeof(float));
                g_p = TAPS;
            }
            float old = g_h[g_p - TAPS];
            g_h[g_p++] = r;
            g_en += (double)r * r - (double)old * old;
            if (g_en < 0) g_en = 0;
            int active = g_en > (double)TAPS * 25.0;
#if ATRIOS_AEC_NLMS
            const float *x = g_h + g_p - TAPS;
            float y = dotp(g_w, x, TAPS);
            float e_nlms = mic - y;
            if (active) {
                float ref_rms = sqrtf((float)(g_en / TAPS) + 1.0f);
                float mu = (fabsf(e_nlms) > 2.2f * ref_rms) ? 0.08f : 0.45f;
                float g = mu * e_nlms / (float)(g_en + (double)TAPS * 20.0);
                for (int t = 0; t < TAPS; t++) g_w[t] += g * x[t];
                ref_active_cnt++;
                blk_ref_active = 1;
                mic_ref_window_active = 1;
            }
            blk_e[i] = e_nlms;
#else
            if (active) {
                ref_active_cnt++;
                blk_ref_active = 1;
                mic_ref_window_active = 1;
            }
            blk_e[i] = mic;
#endif
            blk_r[i] = r;
            blk_mic[i] = mic;

            g_macc += fabsf(mic);
            g_racc_env += fabsf(rraw);
            if (++g_ecnt == ENV_HOP) {
                /* HEALTHIEST: track each capsule's noise floor, speech SNR and
                 * sustained RMS imbalance. The proprietary VQE exposes health
                 * confidence but not its formula; this mirrors its documented
                 * 0.8 RMS ratio / 25-window broken-mic detector. */
                float noise[VQE_MICS];
                float snr[VQE_MICS];
                float max_snr = 0.0f;
                float max_level = 0.0f;
                for (int m = 0; m < VQE_MICS; m++) {
                    float mr = sqrtf((float)(g_msq_acc[m] / ENV_HOP));
                    g_msq_acc[m] = 0.0;
                    g_m_ema[m] = 0.85f * g_m_ema[m] + 0.15f * mr;
                    if (mr < g_m_noise[m]) {
                        g_m_noise[m] = 0.85f * g_m_noise[m] + 0.15f * mr;
                    } else {
                        g_m_noise[m] = 0.998f * g_m_noise[m] + 0.002f * mr;
                    }
                    if (g_m_noise[m] < 10.0f) g_m_noise[m] = 10.0f;
                    if (g_m_noise[m] > 2000.0f) g_m_noise[m] = 2000.0f;
                    noise[m] = g_m_noise[m];
                    snr[m] = g_m_ema[m] / (g_m_noise[m] + 1.0f);
                    if (snr[m] > max_snr) max_snr = snr[m];
                    if (g_m_ema[m] > max_level) max_level = g_m_ema[m];
                }
                float ref_rms = sqrtf((float)(g_ref_energy / ENV_HOP));
                int ref_corr_valid = mic_ref_window_active && ref_rms > 15.0f;
                for (int m = 0; m < VQE_MICS; m++) {
                    double denom = sqrt(g_m_ref_energy[m] * g_ref_energy);
                    float corr = denom > 1.0 ? (float)(fabs(g_m_ref_cross[m]) / denom) : 0.0f;
                    if (corr > 1.0f) corr = 1.0f;
                    if (ref_corr_valid) {
                        g_m_echo_corr[m] = 0.80f * g_m_echo_corr[m] + 0.20f * corr;
                    } else {
                        g_m_echo_corr[m] *= 0.90f;
                    }
                    g_m_ref_cross[m] = 0.0;
                    g_m_ref_energy[m] = 0.0;
                }
                g_ref_energy = 0.0;
                float median_noise = mic_median(noise);
                int candidate = g_best_mic;
                float best_score = -1.0f;
                float scores[VQE_MICS];
                for (int m = 0; m < VQE_MICS; m++) {
                    float noise_quality = 1.5f - noise[m] / (median_noise + 1.0f);
                    if (noise_quality < 0.0f) noise_quality = 0.0f;
                    if (noise_quality > 1.0f) noise_quality = 1.0f;
                    float snr_quality = snr[m] / (snr[m] + 2.2f);
                    /* Prefer high speech SNR when someone is talking; at idle
                     * prefer the quiet, stable capsule. */
                    float score = (max_snr >= 2.2f && max_level >= 45.0f)
                        ? (0.75f * snr_quality + 0.25f * noise_quality)
                        : (0.30f * snr_quality + 0.70f * noise_quality);
                    if (ref_corr_valid) {
                        /* When playback is present, prefer a capsule carrying less
                         * speaker-correlated energy during an emergency failover. */
                        score *= 1.0f - 0.35f * g_m_echo_corr[m];
                    }
                    if (g_m_weak_rms_windows[m] >= MIC_HEALTH_RMS_WINDOWS) score *= 0.10f;
                    scores[m] = score;
                    g_m_health[m] = score * 100.0f;
                    if (g_m_weak_rms_windows[m] < MIC_HEALTH_RMS_WINDOWS && score > best_score) {
                        candidate = m;
                        best_score = score;
                    }
                }
                int current_weak = g_m_weak_rms_windows[g_best_mic] >= MIC_HEALTH_RMS_WINDOWS;
                int candidate_healthy = g_m_weak_rms_windows[candidate] < MIC_HEALTH_RMS_WINDOWS;
                int forced_failover = current_weak && candidate_healthy && candidate != g_best_mic;
                float current_score = scores[g_best_mic];
                /* Local selector hysteresis; the OEM preset's micSwitchThreshold is opaque. */
                int clear_health_win = scores[candidate] > current_score + MIC_SWITCH_SCORE_DELTA;
                if (forced_failover) {
                    g_mic_xfade_from = g_best_mic;
                    g_best_mic = candidate;
                    g_mic_xfade_remaining = ENV_HOP;
                    g_mic_pending = -1;
                    g_mic_pending_windows = 0;
                } else if (!mic_ref_window_active && candidate != g_best_mic && clear_health_win) {
                    if (g_mic_pending == candidate) {
                        g_mic_pending_windows++;
                    } else {
                        g_mic_pending = candidate;
                        g_mic_pending_windows = 1;
                    }
                    /* Three 10 ms observations suppress selector chatter. */
                    if (g_mic_pending_windows >= 3) {
                        g_mic_xfade_from = g_best_mic;
                        g_best_mic = candidate;
                        g_mic_xfade_remaining = ENV_HOP;
                        g_mic_pending = -1;
                        g_mic_pending_windows = 0;
                    }
                } else {
                    g_mic_pending = -1;
                    g_mic_pending_windows = 0;
                }
                mic_ref_window_active = 0;

                /* Update 480 ms stationary noise floor */
                float hop_env = (float)(g_post_acc / ENV_HOP);
                g_post_acc = 0.0;
                g_nr_hist[g_nr_idx] = hop_env;
                g_nr_idx = (g_nr_idx + 1) % NR_HOPS;
                if (g_nr_fill < NR_HOPS) g_nr_fill++;
                float min_h = g_nr_hist[0];
                for (int k = 1; k < g_nr_fill; k++) {
                    if (g_nr_hist[k] < min_h) min_h = g_nr_hist[k];
                }
                g_noise_env = (min_h < 15.0f) ? 15.0f : min_h;

                g_menv[g_ei] = (float)(g_macc / ENV_HOP);
                g_renv[g_ei] = (float)(g_racc_env / ENV_HOP);
                g_ei = (g_ei + 1) % ENV_N;
                g_ecount++;
                g_macc = g_racc_env = 0;
                g_ecnt = 0;
                if (g_ecount % 50 == 0) estimate_delay();
            }
            mp++;
        }

#if ATRIOS_AEC_PBFDAF
        /* Dual-Filter Partitioned-Block Frequency-Domain AEC (192 ms tail) + Nonlinear RES */
        pbfdaf_process_block(blk_mic, blk_r, blk_ref_active, blk_e);
#endif

        int gtcrn_active = gtcrn_ns_is_active();
#if ATRIOS_ENABLE_STFT_KALMAN
        /* Preserve STFT-Kalman echo suppression while disabling its duplicate
         * spectral BNR whenever GTCRN is healthy (or when BNR is disabled). */
        stft_kalman_process_block(blk_e, blk_r, blk_ref_active, (ATRIOS_NS_BNR && !gtcrn_active));
#endif

        /* Preserve clean AEC + beamforming channel (vqe_0, zero GTCRN whisper loss)
         * before GTCRN neural denoiser produces vqe_bnr_0 (Yandex Station 2 dual-VQE). */
        float blk_vqe0[BLK];
        memcpy(blk_vqe0, blk_e, sizeof(blk_vqe0));

        /* Apply local streaming GTCRN neural noise suppressor (when compiled in). */
        gtcrn_ns_process_128(blk_e);
        gtcrn_active = gtcrn_ns_is_active();

        for (int i = 0; i < BLK; i++) {
            float e = blk_e[i];
            float ae = fabsf(e);
            g_sig_env = (ae > g_sig_env) ? (g_sig_env * 0.85f + ae * 0.15f) : (g_sig_env * 0.992f + ae * 0.008f);
            if (gtcrn_active || !ATRIOS_NS_BNR) {
                /* GTCRN owns BNR while active, or BNR is compiled out. */
                g_nr_gain = 1.0f;
            } else {
                float nr_tgt = 1.0f;
                if (g_sig_env < g_noise_env * 1.85f) {
                    nr_tgt = 0.80f;
                } else if (g_sig_env < g_noise_env * 2.50f) {
                    float frac = (g_sig_env - g_noise_env * 1.85f) / (g_noise_env * 0.65f + 1.0f);
                    nr_tgt = 0.80f + 0.20f * frac;
                }
                g_nr_gain += ((nr_tgt > g_nr_gain) ? 0.15f : 0.01f) * (nr_tgt - g_nr_gain);
            }

            /* Keep whispered speech above the quantization/noise floor after
             * AEC, but NEVER boost residual speaker music when ref_active is on! */
            float agc_gate = fmaxf(g_noise_env * 1.35f, 22.0f);
            if (!blk_ref_active && g_sig_env > agc_gate) {
                float agc_tgt = 3400.0f / g_sig_env;
                if (agc_tgt < 1.0f) agc_tgt = 1.0f;
                if (agc_tgt > 6.5f) agc_tgt = 6.5f;
                float rate = (agc_tgt < g_agc_gain) ? 0.04f : 0.025f;
                g_agc_gain += rate * (agc_tgt - g_agc_gain);
            } else {
                g_agc_gain += 0.04f * (1.0f - g_agc_gain);
            }

            float o = e * g_nr_gain * g_agc_gain;
            if (fabsf(o) > 26000.f) o = 26000.f * tanhf(o / 26000.f);
            if (o > 32767.f) o = 32767.f;
            if (o < -32768.f) o = -32768.f;
            if (dual_vqe) {
                float o0 = blk_vqe0[i] * g_agc_gain;
                if (fabsf(o0) > 26000.f) o0 = 26000.f * tanhf(o0 / 26000.f);
                if (o0 > 32767.f) o0 = 32767.f;
                if (o0 < -32768.f) o0 = -32768.f;
                outbuf_dual[outn * 2] = (int16_t)o0;
                outbuf_dual[outn * 2 + 1] = (int16_t)o;
            }
            outbuf[outn++] = (int16_t)o;
            if (lt_raw) {
                float rm = blk_mic[i];
                if (rm > 32767.f) rm = 32767.f;
                if (rm < -32768.f) rm = -32768.f;
                int16_t rs16 = (int16_t)rm;
                fwrite(&rs16, 2, 1, lt_raw);
            }
            if (lt_clean) {
                int16_t cs16 = (int16_t)o;
                fwrite(&cs16, 2, 1, lt_clean);
            }
            if (lt_ref) {
                float rr = blk_r[i];
                if (rr > 32767.f) rr = 32767.f;
                if (rr < -32768.f) rr = -32768.f;
                int16_t rf16 = (int16_t)rr;
                fwrite(&rf16, 2, 1, lt_ref);
            }
            live_done++;
            if (outn == OUT_BLK) {
                if (!lt_clean) {
                    if (dual_vqe) {
                        fwrite(outbuf_dual, 2, OUT_BLK * 2, stdout);
                    } else {
                        fwrite(outbuf, 2, OUT_BLK, stdout);
                    }
                    fflush(stdout);
                }
                outn = 0;
            }
            pw_in += (double)blk_mic[i] * blk_mic[i];
            pw_out += (double)o * o;
            g_post_acc += (double)ae;
        }

        stat_cnt += BLK;
        if (!use_stdin && stat_cnt >= SR / 2) {
            double db = 0;
            if (pw_out > 1.0 && pw_in > 1.0) db = 10.0 * log10(pw_in / pw_out);
            write_stat(db, ref_active_cnt > (SR / 8));
            pw_in = pw_out = 0;
            stat_cnt = 0;
            ref_active_cnt = 0;
        }
    }

    if (outn > 0 && !lt_clean) {
        fwrite(outbuf, 2, (size_t)outn, stdout);
        fflush(stdout);
    }
    if (lt_raw) fclose(lt_raw);
    if (lt_clean) fclose(lt_clean);
    if (lt_ref) fclose(lt_ref);
    stop_vqe_host();
    if (g_child > 0) {
        kill(g_child, SIGTERM);
        waitpid(g_child, NULL, 0);
    }
    if (!use_stdin) unlink(REF_SOCK);
    gtcrn_ns_shutdown();
    return 0;
}
