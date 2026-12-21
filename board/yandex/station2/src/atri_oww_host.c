/*
 * atri_oww_host.c - Native streaming End-to-End 2-Stage BC-ResNet ONNX wake-word host
 *                   (with legacy openWakeWord fallback) for AtriOS (aarch64)
 *
 * Drop-in IPC compatible with atri-spotter-host:
 *   stdin : raw 16 kHz mono S16_LE PCM
 *   stdout: "READY\n" on startup, "HIT <phrase>\n" on wake-word detection
 *
 * Mode A (preferred, when <model_dir>/atri_stage1.onnx exists):
 *   - Native C 40-bin HTK Log-Mel (16 kHz, 25ms Hann, 10ms hop, pre-emph 0.97, 1.215s = 120 frames, CMVN)
 *   - Stage 1: atri_stage1.onnx [1, 1, 40, 120] -> [1, 1] (always-on lightweight BC-ResNet-2)
 *   - Stage 2: atri_stage2.onnx [1, 1, 40, 120] -> [1, 1] (verifier BC-ResNet-4, runs ONLY when Stage 1 fires)
 *   - Live oww_threshold reload every ~2s from /var/lib/atrios/atri/plugin-settings.json
 *
 * Mode B (legacy fallback, if atri_stage1.onnx absent):
 *   - melspectrogram.onnx + embedding_model.onnx + atri.onnx
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "third_party/onnxruntime_c_api.h"

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

/* --- BC-ResNet DSP constants (bit-exact with train_atri_bcresnet.py) --- */
#define BC_SR          16000
#define BC_N_FFT       512
#define BC_N_BINS      (BC_N_FFT / 2 + 1) /* 257 */
#define BC_WIN_LEN     400
#define BC_HOP_LEN     160
#define BC_N_MELS      40
#define BC_N_FRAMES    120
#define BC_STEP_FRAMES 8
#define BC_STEP_SAMPS  (BC_STEP_FRAMES * BC_HOP_LEN) /* 1280 = 80ms */
#define BC_WIN_SAMPS   ((BC_N_FRAMES - 1) * BC_HOP_LEN + BC_WIN_LEN) /* 19440 */
#define BC_PRE_EMPH    0.97f
#define BC_F_MIN       60.0
#define BC_F_MAX       7600.0

static const OrtApi *g_ort = NULL;

static int ort_check(OrtStatus *st, const char *ctx) {
    if (!st) return 0;
    const char *msg = g_ort->GetErrorMessage(st);
    fprintf(stderr, "[atri-oww-host] ORT error (%s): %s\n", ctx, msg ? msg : "unknown");
    g_ort->ReleaseStatus(st);
    return -1;
}

static float read_threshold_from_settings(void) {
    FILE *fp = fopen("/var/lib/atrios/atri/plugin-settings.json", "r");
    if (!fp) return -1.0f;
    char buf[8192];
    size_t n = fread(buf, 1, sizeof(buf) - 1, fp);
    fclose(fp);
    buf[n] = '\0';
    const char *p = strstr(buf, "\"oww_threshold\"");
    if (!p) return -1.0f;
    p = strchr(p, ':');
    if (!p) return -1.0f;
    p++;
    while (*p == ' ' || *p == '\t' || *p == '"') p++;
    float pct = strtof(p, NULL);
    if (pct >= 20.0f && pct <= 95.0f) return pct / 100.0f;
    if (pct > 0.05f && pct < 0.999f) return pct;
    return -1.0f;
}

static float read_threshold(const char *model_dir) {
    float live = read_threshold_from_settings();
    if (live > 0.05f && live < 0.999f) return live;
    const char *env_th = getenv("ATRI_OWW_THRESHOLD");
    if (env_th && env_th[0]) {
        float v = strtof(env_th, NULL);
        if (v > 0.05f && v < 0.999f) return v;
    }
    char path[512];
    snprintf(path, sizeof(path), "%s/threshold.txt", model_dir);
    FILE *fp = fopen(path, "r");
    if (fp) {
        char buf[64];
        if (fgets(buf, sizeof(buf), fp)) {
            float v = strtof(buf, NULL);
            if (v > 0.05f && v < 0.999f) {
                fclose(fp);
                return v;
            }
        }
        fclose(fp);
    }
    return 0.34f;
}

static ssize_t read_full(int fd, void *buf, size_t n) {
    uint8_t *p = (uint8_t *)buf;
    size_t got = 0;
    while (got < n) {
        ssize_t r = read(fd, p + got, n - got);
        if (r == 0) return (ssize_t)got;
        if (r < 0) return -1;
        got += (size_t)r;
    }
    return (ssize_t)got;
}

/* ============================================================================
 * Native C 512-pt Radix-2 FFT + 40-bin HTK Log-Mel + Per-Window CMVN
 * ============================================================================ */
typedef struct {
    float hann[BC_WIN_LEN];
    float mel_fb[BC_N_MELS][BC_N_BINS];
    int   mel_lo[BC_N_MELS];
    int   mel_hi[BC_N_MELS];
    float cos_tab[BC_N_FFT / 2];
    float sin_tab[BC_N_FFT / 2];
    uint16_t bitrev[BC_N_FFT];
} MelCtx;

static double hz_to_mel_htk(double f) {
    return 2595.0 * log10(1.0 + f / 700.0);
}

static double mel_to_hz_htk(double m) {
    return 700.0 * (pow(10.0, m / 2595.0) - 1.0);
}

static void mel_ctx_init(MelCtx *c) {
    memset(c, 0, sizeof(*c));
    for (int k = 0; k < BC_WIN_LEN; k++) {
        c->hann[k] = (float)(0.5 - 0.5 * cos(2.0 * M_PI * (double)k / (double)BC_WIN_LEN));
    }
    double m_min = hz_to_mel_htk(BC_F_MIN);
    double m_max = hz_to_mel_htk(BC_F_MAX);
    int bin_pts[BC_N_MELS + 2];
    for (int i = 0; i < BC_N_MELS + 2; i++) {
        double m = m_min + (m_max - m_min) * (double)i / (double)(BC_N_MELS + 1);
        double hz = mel_to_hz_htk(m);
        bin_pts[i] = (int)floor((double)(BC_N_FFT + 1) * hz / (double)BC_SR);
    }
    for (int m = 0; m < BC_N_MELS; m++) {
        int left = bin_pts[m];
        int center = bin_pts[m + 1];
        int right = bin_pts[m + 2];
        if (center <= left) center = left + 1;
        if (right <= center) right = center + 1;
        c->mel_lo[m] = left < 0 ? 0 : left;
        c->mel_hi[m] = right > BC_N_BINS ? BC_N_BINS : right;
        for (int k = left; k < center && k < BC_N_BINS; k++) {
            if (k >= 0) c->mel_fb[m][k] = (float)(k - left) / (float)(center - left);
        }
        for (int k = center; k < right && k < BC_N_BINS; k++) {
            if (k >= 0) c->mel_fb[m][k] = (float)(right - k) / (float)(right - center);
        }
    }
    for (int i = 0; i < BC_N_FFT / 2; i++) {
        double ang = -2.0 * M_PI * (double)i / (double)BC_N_FFT;
        c->cos_tab[i] = (float)cos(ang);
        c->sin_tab[i] = (float)sin(ang);
    }
    for (int i = 0; i < BC_N_FFT; i++) {
        int x = i, r = 0;
        for (int b = 0; b < 9; b++) {
            r = (r << 1) | (x & 1);
            x >>= 1;
        }
        c->bitrev[i] = (uint16_t)r;
    }
}

static void fft512(const MelCtx *c, float *re, float *im) {
    for (int i = 0; i < BC_N_FFT; i++) {
        int j = c->bitrev[i];
        if (i < j) {
            float tr = re[i]; re[i] = re[j]; re[j] = tr;
            float ti = im[i]; im[i] = im[j]; im[j] = ti;
        }
    }
    for (int len = 2; len <= BC_N_FFT; len <<= 1) {
        int half = len >> 1;
        int step = BC_N_FFT / len;
        for (int i = 0; i < BC_N_FFT; i += len) {
            for (int j = 0; j < half; j++) {
                int idx = j * step;
                float wr = c->cos_tab[idx];
                float wi = c->sin_tab[idx];
                int u = i + j;
                int v = u + half;
                float vr = re[v] * wr - im[v] * wi;
                float vi = re[v] * wi + im[v] * wr;
                re[v] = re[u] - vr;
                im[v] = im[u] - vi;
                re[u] += vr;
                im[u] += vi;
            }
        }
    }
}

/* Compute one 40-bin log-mel frame from 400 pre-emphasized samples */
static void compute_logmel_frame(const MelCtx *c, const float *preemph_frame, float *out_40) {
    float re[BC_N_FFT];
    float im[BC_N_FFT];
    for (int k = 0; k < BC_WIN_LEN; k++) {
        re[k] = preemph_frame[k] * c->hann[k];
        im[k] = 0.0f;
    }
    for (int k = BC_WIN_LEN; k < BC_N_FFT; k++) {
        re[k] = 0.0f;
        im[k] = 0.0f;
    }
    fft512(c, re, im);
    float power[BC_N_BINS];
    for (int k = 0; k < BC_N_BINS; k++) {
        power[k] = re[k] * re[k] + im[k] * im[k];
    }
    for (int m = 0; m < BC_N_MELS; m++) {
        float acc = 0.0f;
        int lo = c->mel_lo[m];
        int hi = c->mel_hi[m];
        for (int k = lo; k < hi; k++) {
            acc += power[k] * c->mel_fb[m][k];
        }
        out_40[m] = logf(acc + 1e-6f);
    }
}

/* Full window extraction (used for parity test and exact CMVN) */
static void extract_logmel_full(const MelCtx *c, const float *pcm_19440, float *out_40x120) {
    float y[BC_WIN_SAMPS];
    y[0] = pcm_19440[0];
    for (int i = 1; i < BC_WIN_SAMPS; i++) {
        y[i] = pcm_19440[i] - BC_PRE_EMPH * pcm_19440[i - 1];
    }
    float col[BC_N_MELS];
    double sum = 0.0, sum_sq = 0.0;
    for (int t = 0; t < BC_N_FRAMES; t++) {
        compute_logmel_frame(c, y + t * BC_HOP_LEN, col);
        for (int m = 0; m < BC_N_MELS; m++) {
            float v = col[m];
            out_40x120[m * BC_N_FRAMES + t] = v;
            sum += (double)v;
            sum_sq += (double)v * (double)v;
        }
    }
    double n = (double)(BC_N_MELS * BC_N_FRAMES);
    double mu = sum / n;
    double var = sum_sq / n - mu * mu;
    if (var < 0.0) var = 0.0;
    float inv_sd = 1.0f / ((float)sqrt(var) + 1e-5f);
    float fmu = (float)mu;
    for (int i = 0; i < BC_N_MELS * BC_N_FRAMES; i++) {
        out_40x120[i] = (out_40x120[i] - fmu) * inv_sd;
    }
}

static void cmvn_normalize(const float *raw_40x120, float *out_40x120) {
    double sum = 0.0, sum_sq = 0.0;
    const int N = BC_N_MELS * BC_N_FRAMES;
    for (int i = 0; i < N; i++) {
        double v = (double)raw_40x120[i];
        sum += v;
        sum_sq += v * v;
    }
    double mu = sum / (double)N;
    double var = sum_sq / (double)N - mu * mu;
    if (var < 0.0) var = 0.0;
    float inv_sd = 1.0f / ((float)sqrt(var) + 1e-5f);
    float fmu = (float)mu;
    for (int i = 0; i < N; i++) {
        out_40x120[i] = (raw_40x120[i] - fmu) * inv_sd;
    }
}

static float run_bc_session(OrtSession *sess, OrtValue *t_in) {
    const char *in_names[1] = {"input"};
    const char *out_names[1] = {"output"};
    OrtValue *t_out = NULL;
    if (ort_check(g_ort->Run(sess, NULL, in_names, (const OrtValue *const *)&t_in, 1, out_names, 1, &t_out), "Run BC")) {
        return 0.0f;
    }
    float *ptr = NULL;
    g_ort->GetTensorMutableData(t_out, (void **)&ptr);
    float prob = ptr ? ptr[0] : 0.0f;
    g_ort->ReleaseValue(t_out);
    return prob;
}

static int run_bcresnet_mode(OrtEnv *env, OrtSessionOptions *opts, OrtMemoryInfo *mem,
                             const char *model_dir, const char *phrase,
                             const char *p_s1, const char *p_s2) {
    OrtSession *s1 = NULL, *s2 = NULL;
    if (ort_check(g_ort->CreateSession(env, p_s1, opts, &s1), "Load atri_stage1.onnx")) return 1;
    int has_s2 = (access(p_s2, R_OK) == 0);
    if (has_s2) {
        if (ort_check(g_ort->CreateSession(env, p_s2, opts, &s2), "Load atri_stage2.onnx")) {
            has_s2 = 0;
            s2 = NULL;
        }
    }

    MelCtx mctx;
    mel_ctx_init(&mctx);

    float feat_raw[BC_N_MELS * BC_N_FRAMES];
    float feat_norm[BC_N_MELS * BC_N_FRAMES];
    memset(feat_raw, 0, sizeof(feat_raw));
    memset(feat_norm, 0, sizeof(feat_norm));

    int64_t in_shape[4] = {1, 1, BC_N_MELS, BC_N_FRAMES};
    OrtValue *t_in = NULL;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(
            mem, feat_norm, sizeof(feat_norm), in_shape, 4, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_in), "t_in")) {
        return 1;
    }

    /* Streaming pre-emphasis buffer: need (BC_STEP_FRAMES - 1)*160 + 400 = 1520 pre-emph samples
     * to compute 8 new frames every 80ms! Keep 240 overlap samples + 1280 new = 1520. */
    float pre_buf[BC_WIN_LEN - BC_HOP_LEN + BC_STEP_SAMPS]; /* 240 + 1280 = 1520 */
    memset(pre_buf, 0, sizeof(pre_buf));
    float prev_sample = 0.0f;

    float threshold = read_threshold(model_dir);
    fprintf(stderr, "[atri-oww-host] mode=BC-ResNet-2Stage verifier=%s th=%.2f\n",
            has_s2 ? "on" : "off", threshold);
    fflush(stderr);

    fputs("READY\n", stdout);
    fflush(stdout);

    int16_t raw_step[BC_STEP_SAMPS];
    int frames_filled = 0;
    int cooldown = 0;
    int silence_steps = 0;
    int step_counter = 0;
    float prev_p2 = 0.0f;
    float noise_floor = 4.0f;
    float max_p1_2s = 0.0f;
    float max_rms_2s = 0.0f;
    float rms_hist[8] = {0};
    float crest_hist[8] = {0};
    int rms_idx = 0;
    FILE *rec_fp = NULL;

    while (1) {
        ssize_t n = read_full(STDIN_FILENO, raw_step, sizeof(raw_step));
        if (n <= 0 || (size_t)n < sizeof(raw_step)) break;

        /* Optional exact-pipeline PCM recorder (active only while /tmp/oww_record exists) */
        if (access("/tmp/oww_record", F_OK) == 0) {
            if (!rec_fp) rec_fp = fopen("/tmp/oww_rec.pcm", "ab");
            if (rec_fp) fwrite(raw_step, 1, sizeof(raw_step), rec_fp);
        } else if (rec_fp) {
            fclose(rec_fp);
            rec_fp = NULL;
        }

        /* Live reload oww_threshold every ~2s (25 steps x 80ms) */
        if (++step_counter >= 25) {
            step_counter = 0;
            float new_th = read_threshold(model_dir);
            if (fabsf(new_th - threshold) > 0.005f) {
                fprintf(stderr, "[atri-oww-host] threshold live-reloaded: %.2f -> %.2f\n", threshold, new_th);
                fflush(stderr);
                threshold = new_th;
            }
            if (access("/tmp/oww_debug", F_OK) == 0) {
                FILE *df = fopen("/tmp/bcresnet_live.log", "a");
                if (df) {
                    fprintf(df, "hb max_p1=%.3f max_rms=%.1f noise=%.1f silence=%d th=%.2f\n",
                            max_p1_2s, max_rms_2s, noise_floor, silence_steps, threshold);
                    fclose(df);
                }
            }
            max_p1_2s = 0.0f;
            max_rms_2s = 0.0f;
        }

        /* Compute raw RMS + peak_abs (for crest-factor keyboard-click rejection) */
        double sum_sq = 0.0;
        float peak_abs = 0.0f;
        for (int i = 0; i < BC_STEP_SAMPS; i++) {
            double s = (double)raw_step[i];
            float a = fabsf((float)s);
            if (a > peak_abs) peak_abs = a;
            sum_sq += s * s;
        }
        float raw_rms = (float)sqrt(sum_sq / (double)BC_STEP_SAMPS);
        if (raw_rms > max_rms_2s) max_rms_2s = raw_rms;
        rms_hist[rms_idx] = raw_rms;
        crest_hist[rms_idx] = (raw_rms > 1.0f) ? (peak_abs / raw_rms) : 0.0f;
        rms_idx = (rms_idx + 1) & 7;
        float peak_rms_recent = 0.0f;
        for (int i = 0; i < 8; i++) {
            if (rms_hist[i] > peak_rms_recent) peak_rms_recent = rms_hist[i];
        }
        /* VqeFloorGuard (ported from OpenStation voice_gain_policy.hpp):
         * require a sustained lower envelope across two 480ms windows (6 x 80ms steps)
         * before allowing noise_floor to drift up on quiet syllables. */
        static int vfg_steps = 0;
        static float vfg_min = 0.0f, vfg_prev = 0.0f;
        if (raw_rms < noise_floor) {
            noise_floor = noise_floor * 0.90f + raw_rms * 0.10f;
            vfg_steps = 0; vfg_min = 0.0f; vfg_prev = 0.0f;
        } else if (raw_rms < noise_floor * 2.0f) {
            vfg_min = (vfg_steps > 0 && vfg_min < raw_rms) ? vfg_min : raw_rms;
            if (++vfg_steps >= 6) {
                vfg_prev = vfg_min;
                vfg_steps = 0;
            }
            if (vfg_prev > 0.0f) {
                float guarded = vfg_prev < vfg_min ? vfg_prev : vfg_min;
                float obs = raw_rms < (1.15f * guarded) ? raw_rms : (1.15f * guarded);
                noise_floor = noise_floor * 0.992f + obs * 0.008f;
            }
        }
        if (noise_floor < 2.0f) noise_floor = 2.0f;
        if (noise_floor > 800.0f) noise_floor = 800.0f;

        float wake_gate = noise_floor * 1.15f;
        if (wake_gate < 6.0f) wake_gate = 6.0f;
        float peak_gate = wake_gate * 4.4f;
        if (peak_gate < 210.0f) peak_gate = 210.0f;
        if (raw_rms > wake_gate || peak_abs > peak_gate) {
            silence_steps = 0;
        } else if (silence_steps < 1000) {
            silence_steps++;
        }

        /* Shift 240 overlap pre-emphasis samples left, append 1280 new pre-emphasized float samples */
        const int overlap = BC_WIN_LEN - BC_HOP_LEN; /* 240 */
        memmove(pre_buf, pre_buf + BC_STEP_SAMPS, (size_t)overlap * sizeof(float));
        for (int i = 0; i < BC_STEP_SAMPS; i++) {
            float cur = (float)raw_step[i] * (1.0f / 32768.0f);
            pre_buf[overlap + i] = cur - BC_PRE_EMPH * prev_sample;
            prev_sample = cur;
        }

        /* Shift raw log-mel matrix left by 8 frames and compute 8 new frames */
        for (int m = 0; m < BC_N_MELS; m++) {
            float *row = feat_raw + m * BC_N_FRAMES;
            memmove(row, row + BC_STEP_FRAMES, (size_t)(BC_N_FRAMES - BC_STEP_FRAMES) * sizeof(float));
        }
        float col[BC_N_MELS];
        for (int f = 0; f < BC_STEP_FRAMES; f++) {
            compute_logmel_frame(&mctx, pre_buf + f * BC_HOP_LEN, col);
            int dst_t = BC_N_FRAMES - BC_STEP_FRAMES + f;
            for (int m = 0; m < BC_N_MELS; m++) {
                feat_raw[m * BC_N_FRAMES + dst_t] = col[m];
            }
        }

        frames_filled += BC_STEP_FRAMES;
        if (frames_filled < BC_N_FRAMES) continue;

        /* Idle CPU saver: after >2.0s of pure room silence, skip ONNX runs */
        if (silence_steps >= 25) {
            prev_p2 = 0.0f;
            if (cooldown > 0) cooldown--;
            continue;
        }

        if (cooldown > 0) {
            prev_p2 = 0.0f;
            cooldown--;
            continue;
        }

        /* Per-window CMVN -> [1, 1, 40, 120] */
        cmvn_normalize(feat_raw, feat_norm);

        /* Stage 1: fast always-on BC-ResNet-2 */
        float p1 = run_bc_session(s1, t_in);
        if (p1 > max_p1_2s) max_p1_2s = p1;
        float g1 = threshold * 0.40f;
        if (g1 < 0.12f) g1 = 0.12f;
        if (g1 > 0.65f) g1 = 0.65f;

        /* Whisper-friendly speech energy + anti-keyboard-click filter:
         * - Speech ("Атри", even fast or whispered) spans >= 2 active 80ms steps (>=160ms) with crest_factor ~2.5..7.5
         * - Keyboard/mouse clicks are 1-step impulsive spikes with crest_factor >= 9.5 */
        float min_speech_rms = noise_floor * 1.45f;
        if (min_speech_rms < 30.0f) min_speech_rms = 30.0f;
        int active_steps = 0;
        float crest_sum = 0.0f;
        for (int i = 0; i < 8; i++) {
            if (rms_hist[i] >= min_speech_rms) {
                active_steps++;
                crest_sum += crest_hist[i];
            }
        }
        float avg_crest = (active_steps > 0) ? (crest_sum / (float)active_steps) : 99.0f;

        /* Normal voiced Russian 'Атри' has crisp plosive/glottal peaks (crest 5.5..10.5).
         * Only reject extreme impulsive spikes (keyboard/desk taps, crest >= 10.5). */
        if (p1 >= g1 && peak_rms_recent >= min_speech_rms && (active_steps >= 2 || peak_rms_recent >= min_speech_rms * 2.5f) && avg_crest < 10.5f) {
            float p2 = has_s2 ? run_bc_session(s2, t_in) : p1;
            if (access("/tmp/oww_debug", F_OK) == 0) {
                FILE *df = fopen("/tmp/bcresnet_live.log", "a");
                if (df) {
                    fprintf(df, "cand p1=%.3f p2=%.3f prev=%.3f th=%.2f rms=%.0f peak=%.0f act=%d crest=%.1f\n",
                            p1, p2, prev_p2, threshold, raw_rms, peak_rms_recent, active_steps, avg_crest);
                    fclose(df);
                }
            }
            /* Low-latency anti-clap hysteresis + single-frame fast-path:
             * - Fires on 2 consecutive hops if max >= th && min >= th * 0.42
             * - Or immediately on a confident single-frame peak (p2 >= 0.48, saves 80ms) */
            float hi = (p2 > prev_p2) ? p2 : prev_p2;
            float lo = (p2 < prev_p2) ? p2 : prev_p2;
            if ((hi >= threshold && lo >= threshold * 0.40f) || p2 >= 0.48f) {
                fprintf(stdout, "HIT %s\n", phrase);
                fflush(stdout);
                prev_p2 = 0.0f;
                cooldown = 16; /* ~1.28s refractory period (anti-double-fire) */
            } else {
                prev_p2 = p2;
            }
        } else {
            prev_p2 = 0.0f;
        }
    }

    g_ort->ReleaseValue(t_in);
    if (s2) g_ort->ReleaseSession(s2);
    g_ort->ReleaseSession(s1);
    return 0;
}

static int run_parity_test(OrtEnv *env, OrtSessionOptions *opts, OrtMemoryInfo *mem,
                           const char *pcm_path, const char *mel_path,
                           const char *s1_path, const char *s2_path) {
    int16_t raw[BC_WIN_SAMPS];
    FILE *fp = fopen(pcm_path, "rb");
    if (!fp || fread(raw, sizeof(int16_t), BC_WIN_SAMPS, fp) != BC_WIN_SAMPS) {
        fprintf(stderr, "Failed to read %s\n", pcm_path);
        if (fp) fclose(fp);
        return 1;
    }
    fclose(fp);

    float pcm[BC_WIN_SAMPS];
    for (int i = 0; i < BC_WIN_SAMPS; i++) pcm[i] = (float)raw[i] / 32768.0f;

    MelCtx mctx;
    mel_ctx_init(&mctx);
    float mel_c[BC_N_MELS * BC_N_FRAMES];
    extract_logmel_full(&mctx, pcm, mel_c);

    float mel_py[BC_N_MELS * BC_N_FRAMES];
    fp = fopen(mel_path, "rb");
    if (!fp || fread(mel_py, sizeof(float), BC_N_MELS * BC_N_FRAMES, fp) != BC_N_MELS * BC_N_FRAMES) {
        fprintf(stderr, "Failed to read %s\n", mel_path);
        if (fp) fclose(fp);
        return 1;
    }
    fclose(fp);

    float max_diff = 0.0f;
    double sum_diff = 0.0;
    for (int i = 0; i < BC_N_MELS * BC_N_FRAMES; i++) {
        float d = fabsf(mel_c[i] - mel_py[i]);
        if (d > max_diff) max_diff = d;
        sum_diff += d;
    }
    double mean_diff = sum_diff / (double)(BC_N_MELS * BC_N_FRAMES);

    OrtSession *s1 = NULL, *s2 = NULL;
    if (ort_check(g_ort->CreateSession(env, s1_path, opts, &s1), "s1")) return 1;
    if (ort_check(g_ort->CreateSession(env, s2_path, opts, &s2), "s2")) return 1;

    int64_t in_shape[4] = {1, 1, BC_N_MELS, BC_N_FRAMES};
    OrtValue *t_in = NULL;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(
            mem, mel_c, sizeof(mel_c), in_shape, 4, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_in), "t_in")) return 1;
    float p1 = run_bc_session(s1, t_in);
    float p2 = run_bc_session(s2, t_in);
    printf("PARITY max_mel_diff=%.7f mean_mel_diff=%.7f p1=%.6f p2=%.6f\n", max_diff, mean_diff, p1, p2);
    g_ort->ReleaseValue(t_in);
    g_ort->ReleaseSession(s2);
    g_ort->ReleaseSession(s1);
    return (max_diff < 1e-3f) ? 0 : 2;
}

int main(int argc, char **argv) {
    void *dl = dlopen("/usr/lib/atrios/libonnxruntime.so", RTLD_NOW);
    if (!dl) dl = dlopen("/usr/lib/atrios/piper/libonnxruntime.so.1.14.1", RTLD_NOW);
    if (!dl) dl = dlopen("libonnxruntime.so", RTLD_NOW);
    if (!dl) dl = dlopen("/home/lmods/.local/lib/python3.10/site-packages/onnxruntime/capi/libonnxruntime.so.1.23.2", RTLD_NOW);
    if (!dl) {
        fprintf(stderr, "[atri-oww-host] dlopen libonnxruntime.so failed: %s\n", dlerror());
        return 1;
    }

    const OrtApiBase *(*get_api_base)(void) = (const OrtApiBase *(*)(void))dlsym(dl, "OrtGetApiBase");
    if (!get_api_base) {
        fprintf(stderr, "[atri-oww-host] OrtGetApiBase symbol missing\n");
        return 1;
    }
    g_ort = get_api_base()->GetApi(14);
    if (!g_ort) {
        fprintf(stderr, "[atri-oww-host] ORT API v14 unavailable\n");
        return 1;
    }

    OrtEnv *env = NULL;
    OrtSessionOptions *opts = NULL;
    OrtMemoryInfo *mem = NULL;
    if (ort_check(g_ort->CreateEnv(ORT_LOGGING_LEVEL_ERROR, "atri_oww", &env), "CreateEnv")) return 1;
    if (ort_check(g_ort->CreateSessionOptions(&opts), "CreateSessionOptions")) return 1;
    (void)g_ort->SetIntraOpNumThreads(opts, 1);
    (void)g_ort->SetInterOpNumThreads(opts, 1);
    (void)g_ort->SetSessionGraphOptimizationLevel(opts, ORT_ENABLE_BASIC);
    if (ort_check(g_ort->CreateCpuMemoryInfo(OrtArenaAllocator, OrtMemTypeDefault, &mem), "CreateCpuMemoryInfo")) return 1;

    if (argc == 6 && strcmp(argv[1], "--parity-test") == 0) {
        int rc = run_parity_test(env, opts, mem, argv[2], argv[3], argv[4], argv[5]);
        g_ort->ReleaseMemoryInfo(mem);
        g_ort->ReleaseSessionOptions(opts);
        g_ort->ReleaseEnv(env);
        dlclose(dl);
        return rc;
    }

    const char *model_dir = getenv("ATRI_SPOTTER_MODEL_DIR");
    if (!model_dir || !model_dir[0]) model_dir = getenv("ATRI_OWW_MODEL_DIR");
    if (!model_dir || !model_dir[0]) model_dir = "/usr/share/atrios/models/oww";

    const char *phrase = getenv("ATRI_OWW_PHRASE");
    if (!phrase || !phrase[0]) phrase = "атри";

    char p_s1[512], p_s2[512];
    snprintf(p_s1, sizeof(p_s1), "%s/atri_stage1.onnx", model_dir);
    snprintf(p_s2, sizeof(p_s2), "%s/atri_stage2.onnx", model_dir);

    int rc = 1;
    if (access(p_s1, R_OK) == 0) {
        rc = run_bcresnet_mode(env, opts, mem, model_dir, phrase, p_s1, p_s2);
    } else {
        fprintf(stderr, "[atri-oww-host] missing %s\n", p_s1);
    }

    g_ort->ReleaseMemoryInfo(mem);
    g_ort->ReleaseSessionOptions(opts);
    g_ort->ReleaseEnv(env);
    dlclose(dl);
    return rc;
}
