#define _GNU_SOURCE
#define MINIMP3_IMPLEMENTATION
#include "minimp3.h"
#include "neaacdec.h"
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <stdio.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>

#define INBUF_SZ (64 * 1024)
#define MP3_READ_AHEAD (4 * 1024)
#define MP3_SYNC_TAIL (2 * MAX_FREE_FORMAT_FRAME_SIZE + 4)

#define DUCK_FLAG_FILE "/var/run/atrios/ymusic_duck"
#define AUDIO_ENV_TMP "/var/run/atrios/ymusic_audio.tmp"
#define AUDIO_ENV_FILE "/var/run/atrios/ymusic_audio.json"
#define EQ_CONFIG_FILE "/var/lib/atrios/eq.json"
#define AEC_REF_SOCK "/var/run/atrios/aec_ref.sock"

/* ---- 5-Band Stereo Biquad Equalizer (60Hz, 230Hz, 910Hz, 3.6kHz, 14kHz) ---- */
typedef struct {
    float b0, b1, b2, a1, a2;
    float z1[2], z2[2];
} eq_band_t;

static eq_band_t g_eq[5];
static int g_eq_enabled = 0;
static float g_eq_gains[5] = {0.f, 0.f, 0.f, 0.f, 0.f};
static float g_eq_headroom = 1.0f;
static ino_t g_eq_ino = 0;
static off_t g_eq_size = -1;
static long g_eq_nsec = -1;
static time_t g_eq_mtime = 0;
static int g_eq_sr = 44100;


/* ---- Always-on Acoustic Bass Contour (65Hz +3.5dB shelf, 105Hz +1.5dB punch, 320Hz -1.2dB de-mud) ---- */
static eq_band_t g_contour[3];
static int g_contour_sr = 0;

static void contour_reset_state(void) {
    for (int i = 0; i < 3; i++) {
        g_contour[i].z1[0] = g_contour[i].z1[1] = 0.f;
        g_contour[i].z2[0] = g_contour[i].z2[1] = 0.f;
    }
}

static void contour_init_if_needed(int sr) {
    if (sr < 8000) sr = 44100;
    if (sr == g_contour_sr) return;
    g_contour_sr = sr;
    /* [0]: 65Hz low-shelf +3.5dB Q=0.70, [1]: 105Hz peak +1.5dB Q=1.10, [2]: 320Hz peak -1.2dB Q=1.20 */
    static const float cf[3] = {65.f, 105.f, 320.f};
    static const float cg[3] = {3.5f, 1.5f, -1.2f};
    static const float cq[3] = {0.70f, 1.10f, 1.20f};
    for (int i = 0; i < 3; i++) {
        float A = powf(10.f, cg[i] / 40.f);
        float w0 = 2.f * 3.14159265f * cf[i] / (float)sr;
        float cw = cosf(w0), sw = sinf(w0);
        float alpha = sw / (2.f * cq[i]);
        float b0, b1, b2, a0, a1, a2;
        if (i == 0) {
            float s2 = 2.f * sqrtf(A) * alpha;
            b0 = A * ((A + 1.f) - (A - 1.f) * cw + s2);
            b1 = 2.f * A * ((A - 1.f) - (A + 1.f) * cw);
            b2 = A * ((A + 1.f) - (A - 1.f) * cw - s2);
            a0 = (A + 1.f) + (A - 1.f) * cw + s2;
            a1 = -2.f * ((A - 1.f) + (A + 1.f) * cw);
            a2 = (A + 1.f) + (A - 1.f) * cw - s2;
        } else {
            b0 = 1.f + alpha * A;
            b1 = -2.f * cw;
            b2 = 1.f - alpha * A;
            a0 = 1.f + alpha / A;
            a1 = -2.f * cw;
            a2 = 1.f - alpha / A;
        }
        g_contour[i].b0 = b0 / a0;
        g_contour[i].b1 = b1 / a0;
        g_contour[i].b2 = b2 / a0;
        g_contour[i].a1 = a1 / a0;
        g_contour[i].a2 = a2 / a0;
    }
}

static void eq_reset_state(void) {
    for (int i = 0; i < 5; i++) {
        g_eq[i].z1[0] = g_eq[i].z1[1] = 0.f;
        g_eq[i].z2[0] = g_eq[i].z2[1] = 0.f;
    }
    contour_reset_state();
}

static void eq_calc_coeffs(int sr) {
    static const float freqs[5] = {60.f, 230.f, 910.f, 3600.f, 14000.f};
    static const float qs[5] = {0.65f, 0.72f, 0.72f, 0.72f, 0.65f};
    if (sr < 8000) sr = 44100;
    g_eq_sr = sr;
    float max_boost = 0.f;
    for (int i = 0; i < 5; i++) {
        float db = g_eq_gains[i];
        if (db < -12.f) db = -12.f;
        if (db > 12.f) db = 12.f;
        if (db > max_boost) max_boost = db;
        if (fabsf(db) < 0.05f) {
            g_eq[i].b0 = 1.f; g_eq[i].b1 = 0.f; g_eq[i].b2 = 0.f;
            g_eq[i].a1 = 0.f; g_eq[i].a2 = 0.f;
            continue;
        }
        /* Crisp 1.25x musical shelf/peak response for unmistakable live EQ */
        float A = powf(10.f, (db * 1.25f) / 40.f);
        float w0 = 2.f * 3.14159265f * freqs[i] / (float)sr;
        if (w0 > 2.95f) w0 = 2.95f;
        float cw = cosf(w0), sw = sinf(w0);
        float alpha = sw / (2.f * qs[i]);
        float b0, b1, b2, a0, a1, a2;
        if (i == 0) {
            float s2 = 2.f * sqrtf(A) * alpha;
            b0 = A * ((A + 1.f) - (A - 1.f) * cw + s2);
            b1 = 2.f * A * ((A - 1.f) - (A + 1.f) * cw);
            b2 = A * ((A + 1.f) - (A - 1.f) * cw - s2);
            a0 = (A + 1.f) + (A - 1.f) * cw + s2;
            a1 = -2.f * ((A - 1.f) + (A + 1.f) * cw);
            a2 = (A + 1.f) + (A - 1.f) * cw - s2;
        } else if (i == 4) {
            float s2 = 2.f * sqrtf(A) * alpha;
            b0 = A * ((A + 1.f) + (A - 1.f) * cw + s2);
            b1 = -2.f * A * ((A - 1.f) + (A + 1.f) * cw);
            b2 = A * ((A + 1.f) + (A - 1.f) * cw - s2);
            a0 = (A + 1.f) - (A - 1.f) * cw + s2;
            a1 = 2.f * ((A - 1.f) - (A + 1.f) * cw);
            a2 = (A + 1.f) - (A - 1.f) * cw - s2;
        } else {
            b0 = 1.f + alpha * A;
            b1 = -2.f * cw;
            b2 = 1.f - alpha * A;
            a0 = 1.f + alpha / A;
            a1 = -2.f * cw;
            a2 = 1.f - alpha / A;
        }
        g_eq[i].b0 = b0 / a0;
        g_eq[i].b1 = b1 / a0;
        g_eq[i].b2 = b2 / a0;
        g_eq[i].a1 = a1 / a0;
        g_eq[i].a2 = a2 / a0;
    }
    /* Gentle musical pre-headroom (max -3.5 dB) so bass stays full and loud while
     * the soft-knee tanh limiter below catches transient peaks without hard clipping. */
    float eff_boost = (max_boost > 10.0f) ? 10.0f : max_boost;
    g_eq_headroom = (eff_boost > 2.0f) ? powf(10.f, -eff_boost * 0.0175f) : 1.0f;
}

static void eq_reload_if_changed(int sr) {
    struct stat st;
    if (stat(EQ_CONFIG_FILE, &st) != 0) {
        g_eq_enabled = 0;
        return;
    }
    if (st.st_ino == g_eq_ino && st.st_size == g_eq_size && st.st_mtime == g_eq_mtime && st.st_mtim.tv_nsec == g_eq_nsec && sr == g_eq_sr) return;
    g_eq_ino = st.st_ino;
    g_eq_size = st.st_size;
    g_eq_mtime = st.st_mtime;
    g_eq_nsec = st.st_mtim.tv_nsec;
    FILE *fp = fopen(EQ_CONFIG_FILE, "r");
    if (!fp) return;
    char buf[512];
    size_t n = fread(buf, 1, sizeof(buf) - 1, fp);
    fclose(fp);
    buf[n] = '\0';
    g_eq_enabled = (strstr(buf, "\"enabled\":true") != NULL || strstr(buf, "\"enabled\": true") != NULL) ? 1 : 0;
    const char *bp = strstr(buf, "\"bands\"");
    if (bp) {
        bp = strchr(bp, '[');
        if (bp) {
            bp++;
            for (int i = 0; i < 5; i++) {
                char *endp = NULL;
                float val = strtof(bp, &endp);
                if (endp == bp) break;
                g_eq_gains[i] = val;
                bp = endp;
                while (*bp == ' ' || *bp == ',' || *bp == '\t') bp++;
            }
        }
    }
    eq_calc_coeffs(sr);
}

/*
 * AEC reference socket contract: 48 kHz stereo S16_LE.
 * Resamples PCM from actual sink_rate (44100 in legacy mode, or active ALSA rate
 * in --alsa-daemon mode) to 48000 Hz.
 */
#define AEC_REF_RATE 48000.0
#define AEC_REF_MAX_FRAMES 4096
static int16_t g_aec_ref_resampled[AEC_REF_MAX_FRAMES * 2];
static double g_aec_ref_phase;
static int16_t g_aec_ref_prev[2];
static int g_aec_ref_resampler_ready;

static void aec_ref_reset(void) {
    g_aec_ref_phase = 0.0;
    g_aec_ref_prev[0] = g_aec_ref_prev[1] = 0;
    g_aec_ref_resampler_ready = 0;
}

static size_t resample_aec_reference(const int16_t *stereo, size_t n_frames, double sink_rate) {
    if (!stereo || n_frames == 0) return 0;
    if (sink_rate < 8000.0) sink_rate = 44100.0;
    if (fabs(sink_rate - AEC_REF_RATE) < 1.0) {
        size_t copy = n_frames > AEC_REF_MAX_FRAMES ? AEC_REF_MAX_FRAMES : n_frames;
        memcpy(g_aec_ref_resampled, stereo, copy * 2 * sizeof(int16_t));
        return copy;
    }
    const double step = AEC_REF_RATE / sink_rate;
    size_t out_frames = 0;
    if (!g_aec_ref_resampler_ready) {
        g_aec_ref_prev[0] = stereo[0];
        g_aec_ref_prev[1] = stereo[1];
        g_aec_ref_resampler_ready = 1;
    }
    for (size_t i = 0; i < n_frames; i++) {
        const int16_t cur[2] = {stereo[i * 2], stereo[i * 2 + 1]};
        g_aec_ref_phase += step;
        while (g_aec_ref_phase >= 1.0 && out_frames < AEC_REF_MAX_FRAMES) {
            double t = 1.0 - (g_aec_ref_phase - 1.0) / step;
            if (t < 0.0) t = 0.0;
            if (t > 1.0) t = 1.0;
            for (int ch = 0; ch < 2; ch++) {
                double sample = (double)g_aec_ref_prev[ch] +
                    ((double)cur[ch] - (double)g_aec_ref_prev[ch]) * t;
                long rounded = lround(sample);
                if (rounded > 32767) rounded = 32767;
                if (rounded < -32768) rounded = -32768;
                g_aec_ref_resampled[out_frames * 2 + (size_t)ch] = (int16_t)rounded;
            }
            out_frames++;
            g_aec_ref_phase -= 1.0;
        }
        g_aec_ref_prev[0] = cur[0];
        g_aec_ref_prev[1] = cur[1];
    }
    return out_frames;
}

static void send_aec_ref(int fd, const struct sockaddr_un *addr, const int16_t *stereo, size_t n_frames, double sink_rate) {
    if (fd < 0 || n_frames == 0) return;
    size_t frames = resample_aec_reference(stereo, n_frames, sink_rate);
    const uint8_t *p = (const uint8_t *)g_aec_ref_resampled;
    size_t rem = frames * 4;
    while (rem > 0) {
        size_t chunk = (rem > 4096) ? 4096 : rem;
        (void)sendto(fd, p, chunk, MSG_DONTWAIT, (const struct sockaddr *)addr, sizeof(*addr));
        p += chunk;
        rem -= chunk;
    }
}

/* ---- Shared DSP pipeline (EQ + Vibe 4-band envelope + ducking + stereo upmix) ---- */
typedef struct {
    float cur_gain;
    float fade_gain;
    float fade_step;
    int fade_samples_left;
    unsigned int frame_cnt;
    int ducked;
    float lp_bass, lp_mid, prev_x;
    float smooth_bass, smooth_mid, smooth_high, smooth_eng;
    float avg_bass, avg_eng, smooth_beat;
} dsp_state_t;

static void dsp_reset(dsp_state_t *d) {
    memset(d, 0, sizeof(*d));
    d->cur_gain = 1.0f;
    d->fade_gain = 1.0f;
    d->fade_step = 0.0f;
    d->fade_samples_left = 0;
}

static void dsp_start_fade(dsp_state_t *d, float start_gain, float target_gain, int samples) {
    if (samples < 1) samples = 1;
    d->fade_gain = start_gain;
    d->fade_step = (target_gain - start_gain) / (float)samples;
    d->fade_samples_left = samples;
}

static const int16_t *dsp_process_frame(
    dsp_state_t *d,
    mp3d_sample_t *pcm,
    int samples,
    int channels,
    int hz,
    int16_t *stereo_scratch
) {
    int ch = (channels == 1) ? 1 : channels;
    int total = samples * ch;
    int eff_sr = (hz > 0) ? hz : 44100;
    contour_init_if_needed(eff_sr);
    eq_reload_if_changed(eff_sr);

    {
        /* -1.5 dB contour headroom so sub-bass stays deep & punchy without clipping */
        const float pre = g_eq_enabled ? (0.84f * g_eq_headroom) : 0.84f;
        const float knee = 27850.0f;
        const float span = 4850.0f; /* asymptotic ceiling ~32700 */
        for (int i = 0; i < samples; i++) {
            for (int c = 0; c < ch && c < 2; c++) {
                float x = (float)pcm[i * ch + c] * pre;
                for (int k = 0; k < 3; k++) {
                    float y = g_contour[k].b0 * x + g_contour[k].z1[c];
                    g_contour[k].z1[c] = g_contour[k].b1 * x - g_contour[k].a1 * y + g_contour[k].z2[c];
                    g_contour[k].z2[c] = g_contour[k].b2 * x - g_contour[k].a2 * y;
                    x = y;
                }
                if (g_eq_enabled) {
                    for (int b = 0; b < 5; b++) {
                        float y = g_eq[b].b0 * x + g_eq[b].z1[c];
                        g_eq[b].z1[c] = g_eq[b].b1 * x - g_eq[b].a1 * y + g_eq[b].z2[c];
                        g_eq[b].z2[c] = g_eq[b].b2 * x - g_eq[b].a2 * y;
                        x = y;
                    }
                }
                if (x > knee) {
                    x = knee + span * tanhf((x - knee) / span);
                } else if (x < -knee) {
                    x = -knee - span * tanhf((-x - knee) / span);
                }
                if (x > 32767.f) x = 32767.f;
                else if (x < -32768.f) x = -32768.f;
                pcm[i * ch + c] = (int16_t)x;
            }
        }
    }

    double sum_bass = 0.0, sum_mid = 0.0, sum_high = 0.0, sum_all = 0.0;
    const float alpha_bass = 0.036f;
    const float alpha_mid = 0.28f;
    for (int i = 0; i < total; i += ch) {
        float x = (float)pcm[i] / 32768.0f;
        d->lp_bass += alpha_bass * (x - d->lp_bass);
        d->lp_mid += alpha_mid * (x - d->lp_mid);
        float mid = d->lp_mid - d->lp_bass;
        float high = (x - d->lp_mid) * 0.7f + (x - d->prev_x) * 0.3f;
        d->prev_x = x;
        sum_bass += (double)(d->lp_bass * d->lp_bass);
        sum_mid += (double)(mid * mid);
        sum_high += (double)(high * high);
        sum_all += (double)(x * x);
    }
    float inv_n = (samples > 0) ? (1.0f / (float)samples) : 1.0f;
    float bass = fminf(1.0f, sqrtf((float)sum_bass * inv_n) * 4.0f);
    float mid = fminf(1.0f, sqrtf((float)sum_mid * inv_n) * 3.8f);
    float high = fminf(1.0f, sqrtf((float)sum_high * inv_n) * 5.2f);
    float eng = fminf(1.0f, sqrtf((float)sum_all * inv_n) * 3.0f);
    d->smooth_bass = d->smooth_bass * 0.50f + bass * 0.50f;
    d->smooth_mid = d->smooth_mid * 0.52f + mid * 0.48f;
    d->smooth_high = d->smooth_high * 0.45f + high * 0.55f;
    d->smooth_eng = d->smooth_eng * 0.55f + eng * 0.45f;
    d->avg_bass = d->avg_bass * 0.92f + bass * 0.08f;
    d->avg_eng = d->avg_eng * 0.92f + eng * 0.08f;
    float flux = fmaxf(0.0f, (bass - d->avg_bass) * 3.2f + (eng - d->avg_eng) * 1.8f);
    float beat = fminf(1.0f, flux);
    d->smooth_beat = (beat > d->smooth_beat) ? beat : (d->smooth_beat * 0.78f);

    if ((d->frame_cnt & 3u) == 0u) {
        FILE *fp = fopen(AUDIO_ENV_TMP, "w");
        if (fp) {
            fprintf(fp, "{\"b\":%.2f,\"v\":%.2f,\"h\":%.2f,\"e\":%.2f,\"p\":%.2f}\n",
                d->smooth_bass, d->smooth_mid, d->smooth_high, d->smooth_eng, d->smooth_beat);
            fclose(fp);
            rename(AUDIO_ENV_TMP, AUDIO_ENV_FILE);
        }
    }

    if ((d->frame_cnt++ & 1u) == 0u) {
        d->ducked = (access(DUCK_FLAG_FILE, F_OK) == 0) ? 1 : 0;
    }
    float target = d->ducked ? 0.35f : 1.0f;
    int need_duck = (d->cur_gain != target || d->cur_gain < 0.999f);
    int need_fade = (d->fade_samples_left > 0 || d->fade_gain < 0.999f);
    if (need_duck || need_fade) {
        float duck_step = need_duck ? ((target - d->cur_gain) / (float)(total > 0 ? total : 1)) : 0.0f;
        for (int i = 0; i < samples; i++) {
            if (need_duck) d->cur_gain += duck_step;
            if (d->fade_samples_left > 0) {
                d->fade_gain += d->fade_step;
                d->fade_samples_left--;
                if (d->fade_gain < 0.0f) d->fade_gain = 0.0f;
                else if (d->fade_gain > 1.0f) d->fade_gain = 1.0f;
            }
            float g = d->cur_gain * d->fade_gain;
            for (int c = 0; c < ch; c++) {
                int idx = i * ch + c;
                int32_t v = (int32_t)((float)pcm[idx] * g);
                if (v > 32767) v = 32767;
                else if (v < -32768) v = -32768;
                pcm[idx] = (int16_t)v;
            }
        }
        d->cur_gain = target;
    }

    if (channels == 1) {
        for (int i = 0; i < samples; i++) {
            stereo_scratch[2 * i] = pcm[i];
            stereo_scratch[2 * i + 1] = pcm[i];
        }
        return stereo_scratch;
    }
    return pcm;
}

/* ---- Dynamic libasound.so.2 loader (zero extra build dependencies) ---- */
#define SND_PCM_STREAM_PLAYBACK 0
#define SND_PCM_FORMAT_S16_LE 2
#define SND_PCM_ACCESS_RW_INTERLEAVED 3
#define ALSA_LATENCY_US 36000u

typedef struct {
    void *handle;
    int (*pcm_open)(void **pcm, const char *name, int stream, int mode);
    int (*pcm_set_params)(void *pcm, int format, int access, unsigned int channels,
                          unsigned int rate, int soft_resample, unsigned int latency);
    long (*pcm_writei)(void *pcm, const void *buffer, unsigned long size);
    int (*pcm_recover)(void *pcm, int err, int silent);
    int (*pcm_drop)(void *pcm);
    int (*pcm_drain)(void *pcm);
    int (*pcm_prepare)(void *pcm);
    int (*pcm_close)(void *pcm);
    const char *(*strerror_fn)(int errnum);
} alsa_api_t;

static int alsa_load(alsa_api_t *a) {
    memset(a, 0, sizeof(*a));
    a->handle = dlopen("libasound.so.2", RTLD_LAZY);
    if (!a->handle) a->handle = dlopen("libasound.so", RTLD_LAZY);
    if (!a->handle) return -1;
    a->pcm_open = dlsym(a->handle, "snd_pcm_open");
    a->pcm_set_params = dlsym(a->handle, "snd_pcm_set_params");
    a->pcm_writei = dlsym(a->handle, "snd_pcm_writei");
    a->pcm_recover = dlsym(a->handle, "snd_pcm_recover");
    a->pcm_drop = dlsym(a->handle, "snd_pcm_drop");
    a->pcm_drain = dlsym(a->handle, "snd_pcm_drain");
    a->pcm_prepare = dlsym(a->handle, "snd_pcm_prepare");
    a->pcm_close = dlsym(a->handle, "snd_pcm_close");
    a->strerror_fn = dlsym(a->handle, "snd_strerror");
    if (!a->pcm_open || !a->pcm_set_params || !a->pcm_writei ||
        !a->pcm_recover || !a->pcm_drop || !a->pcm_drain ||
        !a->pcm_prepare || !a->pcm_close) {
        dlclose(a->handle);
        a->handle = NULL;
        return -1;
    }
    return 0;
}

static int alsa_configure(const alsa_api_t *a, void *pcm, unsigned int rate) {
    if (rate < 8000 || rate > 96000) rate = 44100;
    return a->pcm_set_params(
        pcm,
        SND_PCM_FORMAT_S16_LE,
        SND_PCM_ACCESS_RW_INTERLEAVED,
        2,
        rate,
        1,
        ALSA_LATENCY_US
    );
}

/* ---- Persistent --alsa-daemon mode ----
 * Control socket (AF_UNIX SOCK_DGRAM, out-of-band, instant preemption):
 *   "RESET <gen> <skip_samples>"  -> drop ALSA, reset decoder, switch to gen
 *   "PAUSE <0|1>"                 -> drop ALSA & pause / resume
 *   "STOP <gen>"                  -> drop ALSA & idle (if gen==0 or gen==active_gen)
 *   "QUIT"                        -> clean exit
 *
 * Stdin (framed binary packets, strictly ordered per gen):
 *   [u8 op][u32_le gen][u32_le len][len bytes]
 *   op=1: MP3 payload; op=4: in-band EOS (len=0)
 *
 * Stdout (line-buffered events):
 *   "STARTED\n"
 *   "READY <gen>\n"
 *   "EOS <gen>\n"
 */
#define PKT_HDR_SZ 9
#define PKT_OP_DATA 1
#define PKT_OP_EOS 4

static uint32_t read_u32_le(const uint8_t *p) {
    return (uint32_t)p[0] | ((uint32_t)p[1] << 8) |
           ((uint32_t)p[2] << 16) | ((uint32_t)p[3] << 24);
}

typedef struct {
    int active;
    int paused;
    int eos_pending;
    int sent_ready;
    int quit;
    uint32_t active_gen;
    uint64_t skip_samples;
    size_t filled;
    int need_more;
} daemon_state_t;

static void drain_ctrl_socket(
    int ctrl_fd,
    const alsa_api_t *alsa,
    void *pcm,
    mp3dec_t *mp3d,
    dsp_state_t *dsp,
    daemon_state_t *st
) {
    char msg[128];
    for (;;) {
        ssize_t n = recv(ctrl_fd, msg, sizeof(msg) - 1, MSG_DONTWAIT);
        if (n <= 0) break;
        msg[n] = '\0';
        while (n > 0 && (msg[n - 1] == '\n' || msg[n - 1] == '\r')) msg[--n] = '\0';

        unsigned long gen = 0;
        unsigned long long skip = 0;
        int flag = 0;
        int fade_ms = 0;
        if (sscanf(msg, "RESET_FADE %lu %llu", &gen, &skip) == 2) {
            alsa->pcm_drop(pcm);
            alsa->pcm_prepare(pcm);
            mp3dec_init(mp3d);
            eq_reset_state();
            aec_ref_reset();
            dsp_reset(dsp);
            dsp_start_fade(dsp, 0.0f, 1.0f, 44100 * 18 / 10);
            st->active = 1;
            st->paused = 0;
            st->eos_pending = 0;
            st->sent_ready = 0;
            st->active_gen = (uint32_t)gen;
            st->skip_samples = (uint64_t)skip;
            st->filled = 0;
            st->need_more = 0;
        } else if (sscanf(msg, "FADE_OUT %d", &fade_ms) == 1) {
            if (fade_ms < 100) fade_ms = 100;
            if (fade_ms > 8000) fade_ms = 8000;
            dsp_start_fade(dsp, dsp->fade_gain, 0.0f, (int)((int64_t)44100 * fade_ms / 1000));
        } else if (sscanf(msg, "RESET %lu %llu", &gen, &skip) == 2) {
            alsa->pcm_drop(pcm);
            alsa->pcm_prepare(pcm);
            mp3dec_init(mp3d);
            eq_reset_state();
            aec_ref_reset();
            dsp_reset(dsp);
            st->active = 1;
            st->paused = 0;
            st->eos_pending = 0;
            st->sent_ready = 0;
            st->active_gen = (uint32_t)gen;
            st->skip_samples = (uint64_t)skip;
            st->filled = 0;
            st->need_more = 0;
        } else if (sscanf(msg, "PAUSE %d", &flag) == 1) {
            if (flag) {
                st->paused = 1;
                alsa->pcm_drop(pcm);
                alsa->pcm_prepare(pcm);
            } else {
                st->paused = 0;
            }
        } else if (sscanf(msg, "STOP %lu", &gen) == 1) {
            if (gen == 0 || (uint32_t)gen == st->active_gen) {
                alsa->pcm_drop(pcm);
                alsa->pcm_prepare(pcm);
                st->active = 0;
                st->paused = 0;
                st->eos_pending = 0;
                st->sent_ready = 0;
                st->filled = 0;
                st->need_more = 0;
                unlink(AUDIO_ENV_FILE);
            }
        } else if (strcmp(msg, "QUIT") == 0) {
            alsa->pcm_drop(pcm);
            st->quit = 1;
        }
    }
}

static int run_alsa_daemon(const char *ctrl_path) {
    alsa_api_t alsa;
    if (alsa_load(&alsa) != 0) {
        fprintf(stderr, "atri-mp3dec: failed to load libasound.so.2\n");
        return 10;
    }
    void *pcm = NULL;
    unsigned int pcm_rate = 44100;
    int err = alsa.pcm_open(&pcm, "default", SND_PCM_STREAM_PLAYBACK, 0);
    if (err < 0) {
        fprintf(stderr, "atri-mp3dec: snd_pcm_open(default) failed: %s\n",
                alsa.strerror_fn ? alsa.strerror_fn(err) : "err");
        return 11;
    }
    err = alsa_configure(&alsa, pcm, pcm_rate);
    if (err < 0) {
        fprintf(stderr, "atri-mp3dec: snd_pcm_set_params failed: %s\n",
                alsa.strerror_fn ? alsa.strerror_fn(err) : "err");
        alsa.pcm_close(pcm);
        return 12;
    }

    int ctrl_fd = socket(AF_UNIX, SOCK_DGRAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
    if (ctrl_fd < 0) {
        perror("atri-mp3dec: ctrl socket");
        alsa.pcm_close(pcm);
        return 13;
    }
    unlink(ctrl_path);
    struct sockaddr_un ctrl_addr;
    memset(&ctrl_addr, 0, sizeof(ctrl_addr));
    ctrl_addr.sun_family = AF_UNIX;
    strncpy(ctrl_addr.sun_path, ctrl_path, sizeof(ctrl_addr.sun_path) - 1);
    if (bind(ctrl_fd, (struct sockaddr *)&ctrl_addr, sizeof(ctrl_addr)) != 0) {
        perror("atri-mp3dec: bind ctrl socket");
        close(ctrl_fd);
        alsa.pcm_close(pcm);
        return 14;
    }

    int flags = fcntl(STDIN_FILENO, F_GETFL, 0);
    if (flags >= 0) fcntl(STDIN_FILENO, F_SETFL, flags | O_NONBLOCK);
    setvbuf(stdout, NULL, _IOLBF, 0);

    int aec_fd = socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0);
    struct sockaddr_un aec_addr;
    memset(&aec_addr, 0, sizeof(aec_addr));
    aec_addr.sun_family = AF_UNIX;
    strncpy(aec_addr.sun_path, AEC_REF_SOCK, sizeof(aec_addr.sun_path) - 1);

    static uint8_t buf[INBUF_SZ];
    static mp3d_sample_t pcm_buf[MINIMP3_MAX_SAMPLES_PER_FRAME];
    static int16_t stereo_scratch[MINIMP3_MAX_SAMPLES_PER_FRAME * 2];
    static uint8_t discard_buf[8192];

    mp3dec_t mp3d;
    mp3dec_init(&mp3d);
    eq_calc_coeffs(44100);
    dsp_state_t dsp;
    dsp_reset(&dsp);
    daemon_state_t st;
    memset(&st, 0, sizeof(st));

    /* Framing parser state for stdin */
    uint8_t hdr[PKT_HDR_SZ];
    size_t hdr_pos = 0;
    uint8_t pkt_op = 0;
    uint32_t pkt_gen = 0;
    uint32_t pkt_rem = 0;
    int stdin_eof = 0;

    printf("STARTED\n");
    fflush(stdout);

    while (!st.quit && !stdin_eof) {
        drain_ctrl_socket(ctrl_fd, &alsa, pcm, &mp3d, &dsp, &st);
        if (st.quit) break;

        /* Pull stdin packets when we need data OR need to discard stale gen packets */
        int want_stdin = (!st.active || st.paused || st.filled < INBUF_SZ - 4096 || (pkt_rem > 0 && pkt_gen != st.active_gen));
        if (want_stdin) {
            for (int iter = 0; iter < 16; iter++) {
                if (pkt_rem == 0) {
                    ssize_t r = read(STDIN_FILENO, hdr + hdr_pos, PKT_HDR_SZ - hdr_pos);
                    if (r == 0) { stdin_eof = 1; break; }
                    if (r < 0) {
                        if (errno == EAGAIN || errno == EWOULDBLOCK) break;
                        if (errno == EINTR) continue;
                        stdin_eof = 1;
                        break;
                    }
                    hdr_pos += (size_t)r;
                    if (hdr_pos < PKT_HDR_SZ) break;
                    hdr_pos = 0;
                    pkt_op = hdr[0];
                    pkt_gen = read_u32_le(hdr + 1);
                    pkt_rem = read_u32_le(hdr + 5);
                    if (pkt_op == PKT_OP_EOS) {
                        if (st.active && pkt_gen == st.active_gen) {
                            st.eos_pending = 1;
                        }
                        pkt_rem = 0;
                        continue;
                    }
                    if (pkt_op != PKT_OP_DATA) {
                        /* Unknown opcode: skip remaining if any */
                        continue;
                    }
                }
                if (pkt_rem > 0) {
                    int is_cur = (st.active && pkt_op == PKT_OP_DATA && pkt_gen == st.active_gen);
                    if (!is_cur) {
                        size_t want = pkt_rem < sizeof(discard_buf) ? pkt_rem : sizeof(discard_buf);
                        ssize_t r = read(STDIN_FILENO, discard_buf, want);
                        if (r == 0) { stdin_eof = 1; break; }
                        if (r < 0) {
                            if (errno == EAGAIN || errno == EWOULDBLOCK) break;
                            if (errno == EINTR) continue;
                            stdin_eof = 1;
                            break;
                        }
                        pkt_rem -= (uint32_t)r;
                    } else {
                        size_t space = INBUF_SZ - st.filled;
                        if (space == 0) break;
                        size_t want = pkt_rem < space ? pkt_rem : space;
                        ssize_t r = read(STDIN_FILENO, buf + st.filled, want);
                        if (r == 0) { stdin_eof = 1; break; }
                        if (r < 0) {
                            if (errno == EAGAIN || errno == EWOULDBLOCK) break;
                            if (errno == EINTR) continue;
                            stdin_eof = 1;
                            break;
                        }
                        st.filled += (size_t)r;
                        pkt_rem -= (uint32_t)r;
                        st.need_more = 0;
                    }
                }
            }
        }
        if (stdin_eof) break;

        drain_ctrl_socket(ctrl_fd, &alsa, pcm, &mp3d, &dsp, &st);
        if (st.quit) break;

        int can_decode = st.active && !st.paused &&
            ((st.filled >= MP3_READ_AHEAD && !st.need_more) || (st.eos_pending && st.filled > 0));

        if (!can_decode) {
            if (st.active && !st.paused && st.eos_pending && st.filled == 0) {
                uint32_t done_gen = st.active_gen;
                alsa.pcm_drain(pcm);
                alsa.pcm_prepare(pcm);
                drain_ctrl_socket(ctrl_fd, &alsa, pcm, &mp3d, &dsp, &st);
                if (st.active && st.active_gen == done_gen) {
                    printf("EOS %u\n", done_gen);
                    fflush(stdout);
                    st.active = 0;
                    st.eos_pending = 0;
                    unlink(AUDIO_ENV_FILE);
                }
                continue;
            }
            struct pollfd pfds[2];
            pfds[0].fd = ctrl_fd;
            pfds[0].events = POLLIN;
            pfds[1].fd = STDIN_FILENO;
            pfds[1].events = (st.active && st.paused && st.filled >= INBUF_SZ - 4096 && pkt_gen == st.active_gen)
                ? 0 : POLLIN;
            (void)poll(pfds, 2, 50);
            continue;
        }

        mp3dec_frame_info_t info = {0};
        int samples = mp3dec_decode_frame(&mp3d, buf, (int)st.filled, pcm_buf, &info);
        if (!st.eos_pending && !samples && info.hz == 0 && (size_t)info.frame_bytes == st.filled) {
            if (st.filled > MP3_SYNC_TAIL) {
                memmove(buf, buf + st.filled - MP3_SYNC_TAIL, MP3_SYNC_TAIL);
                st.filled = MP3_SYNC_TAIL;
            }
            st.need_more = 1;
            continue;
        }
        if (info.frame_bytes > 0) {
            size_t consume = (size_t)info.frame_bytes;
            if (consume >= st.filled) st.filled = 0;
            else {
                memmove(buf, buf + consume, st.filled - consume);
                st.filled -= consume;
            }
        } else if (st.eos_pending) {
            st.filled = 0;
            continue;
        } else {
            if (st.filled >= INBUF_SZ) {
                memmove(buf, buf + 1, st.filled - 1);
                st.filled--;
            }
            st.need_more = 1;
            continue;
        }

        if (st.skip_samples && info.layer == 3 && info.hz > 0) {
            const uint64_t frames = info.hz >= 32000 ? 1152 : 576;
            const uint64_t discard = st.skip_samples < frames ? st.skip_samples : frames;
            st.skip_samples -= discard;
            if (discard >= (uint64_t)samples) continue;
            samples -= (int)discard;
            memmove(pcm_buf, pcm_buf + discard * (size_t)info.channels,
                    (size_t)samples * (size_t)info.channels * sizeof(*pcm_buf));
        }

        if (samples > 0) {
            if (info.hz >= 8000 && (unsigned int)info.hz != pcm_rate) {
                alsa.pcm_drop(pcm);
                if (alsa_configure(&alsa, pcm, (unsigned int)info.hz) == 0) {
                    pcm_rate = (unsigned int)info.hz;
                    aec_ref_reset();
                } else {
                    alsa.pcm_prepare(pcm);
                }
            }
            const int16_t *out = dsp_process_frame(&dsp, pcm_buf, samples, info.channels, info.hz, stereo_scratch);
            send_aec_ref(aec_fd, &aec_addr, out, (size_t)samples, (double)pcm_rate);

            size_t written = 0;
            uint32_t frame_gen = st.active_gen;
            while (written < (size_t)samples) {
                long r = alsa.pcm_writei(pcm, out + written * 2, (unsigned long)((size_t)samples - written));
                if (r < 0) {
                    int rec = alsa.pcm_recover(pcm, (int)r, 1);
                    if (rec < 0) {
                        alsa.pcm_prepare(pcm);
                        break;
                    }
                    drain_ctrl_socket(ctrl_fd, &alsa, pcm, &mp3d, &dsp, &st);
                    if (!st.active || st.paused || st.active_gen != frame_gen || st.quit) break;
                    continue;
                }
                written += (size_t)r;
            }
            if (!st.sent_ready && st.active && st.active_gen == frame_gen) {
                st.sent_ready = 1;
                printf("READY %u\n", frame_gen);
                fflush(stdout);
            }
        }
    }

    unlink(AUDIO_ENV_FILE);
    unlink(ctrl_path);
    if (aec_fd >= 0) close(aec_fd);
    close(ctrl_fd);
    alsa.pcm_drop(pcm);
    alsa.pcm_close(pcm);
    if (alsa.handle) dlclose(alsa.handle);
    return 0;
}

/* ---- ADTS AAC / HE-AAC (AAC+) decoding via vendored FAAD2 ---- */
typedef struct {
    double pos;
    int16_t prev_l;
    int16_t prev_r;
    int has_prev;
} aac_resamp_t;

static size_t emit_pcm_44100(
    const int16_t *in_stereo,
    int in_samples,
    int in_sr,
    aac_resamp_t *rs,
    int aec_fd,
    const struct sockaddr_un *aec_addr
) {
    if (in_samples <= 0) return 0;
    if (in_sr <= 0 || in_sr == 44100) {
        send_aec_ref(aec_fd, aec_addr, in_stereo, (size_t)in_samples, 44100.0);
        fwrite(in_stereo, sizeof(int16_t), (size_t)in_samples * 2, stdout);
        return (size_t)in_samples;
    }
    static int16_t out_buf[8192 * 2];
    const double step = (double)in_sr / 44100.0;
    size_t out_n = 0;
    while (rs->pos < (double)in_samples && out_n < 8192) {
        int i0 = (int)floor(rs->pos);
        double frac = rs->pos - (double)i0;
        int16_t l0, r0, l1, r1;
        if (i0 < 0) {
            l0 = rs->has_prev ? rs->prev_l : in_stereo[0];
            r0 = rs->has_prev ? rs->prev_r : in_stereo[1];
            l1 = in_stereo[0];
            r1 = in_stereo[1];
        } else {
            l0 = in_stereo[i0 * 2];
            r0 = in_stereo[i0 * 2 + 1];
            if (i0 + 1 < in_samples) {
                l1 = in_stereo[(i0 + 1) * 2];
                r1 = in_stereo[(i0 + 1) * 2 + 1];
            } else {
                l1 = l0;
                r1 = r0;
            }
        }
        out_buf[out_n * 2]     = (int16_t)((double)l0 + ((double)l1 - (double)l0) * frac);
        out_buf[out_n * 2 + 1] = (int16_t)((double)r0 + ((double)r1 - (double)r0) * frac);
        out_n++;
        rs->pos += step;
    }
    rs->pos -= (double)in_samples;
    rs->prev_l = in_stereo[(in_samples - 1) * 2];
    rs->prev_r = in_stereo[(in_samples - 1) * 2 + 1];
    rs->has_prev = 1;
    if (out_n > 0) {
        send_aec_ref(aec_fd, aec_addr, out_buf, out_n, 44100.0);
        fwrite(out_buf, sizeof(int16_t), out_n * 2, stdout);
    }
    return out_n;
}

static size_t id3v2_tag_len(const uint8_t *p, size_t n) {
    if (n >= 10 && p[0] == 'I' && p[1] == 'D' && p[2] == '3' &&
        p[3] != 0xFF && p[4] != 0xFF &&
        (p[6] & 0x80) == 0 && (p[7] & 0x80) == 0 &&
        (p[8] & 0x80) == 0 && (p[9] & 0x80) == 0) {
        size_t sz = ((size_t)p[6] << 21) | ((size_t)p[7] << 14) |
                    ((size_t)p[8] << 7) | (size_t)p[9];
        size_t footer = (p[3] == 4 && (p[5] & 0x10)) ? 10 : 0;
        return 10 + sz + footer;
    }
    return 0;
}

/* Returns 1 if p[0..n) begins with a valid ADTS AAC frame header (layer == 00). */
static int is_adts_header(const uint8_t *p, size_t n, size_t *out_len) {
    if (n < 7) return 0;
    if (p[0] != 0xFF || (p[1] & 0xF6) != 0xF0) return 0;
    unsigned sr_idx = (p[2] >> 2) & 0x0Fu;
    if (sr_idx >= 13u) return 0;
    size_t flen = ((size_t)(p[3] & 0x03u) << 11) |
                  ((size_t)p[4] << 3) |
                  ((size_t)(p[5] >> 5) & 0x07u);
    if (flen < 7 || flen > 8192) return 0;
    if (n >= flen + 2) {
        if (p[flen] != 0xFF || (p[flen + 1] & 0xF6) != 0xF0) return 0;
    }
    if (out_len) *out_len = flen;
    return 1;
}

static int run_aac_stream(
    uint8_t *buf,
    size_t filled,
    int eof,
    dsp_state_t *dsp,
    int aec_fd,
    const struct sockaddr_un *aec_addr
) {
    static int16_t stereo_scratch[8192 * 2];
    NeAACDecHandle haac = NeAACDecOpen();
    if (!haac) {
        fprintf(stderr, "atri-mp3dec: NeAACDecOpen failed\n");
        return 1;
    }
    NeAACDecConfigurationPtr cfg = NeAACDecGetCurrentConfiguration(haac);
    if (cfg) {
        cfg->outputFormat = FAAD_FMT_16BIT;
        cfg->downMatrix = 1;
        cfg->defObjectType = LC;
        cfg->dontUpSampleImplicitSBR = 0;
        NeAACDecSetConfiguration(haac, cfg);
    }

    int inited = 0;
    unsigned long sr = 44100;
    unsigned char ch = 2;
    int wrote_pcm = 0;
    aac_resamp_t rs;
    memset(&rs, 0, sizeof(rs));

    while (!eof || filled > 0) {
        if (!eof && filled < 8192) {
            ssize_t n = read(STDIN_FILENO, buf + filled, INBUF_SZ - filled);
            if (n < 0) {
                if (errno == EINTR) continue;
                perror("Reading AAC input");
                break;
            }
            if (n == 0) eof = 1;
            else filled += (size_t)n;
            if (!eof && filled < 2048) continue;
        }
        if (filled == 0) break;

        if (!inited) {
            /* Resync to ADTS header before NeAACDecInit */
            size_t skip = 0;
            size_t flen = 0;
            while (skip + 7 <= filled && !is_adts_header(buf + skip, filled - skip, &flen)) {
                skip++;
            }
            if (skip > 0) {
                if (skip >= filled) { filled = 0; continue; }
                memmove(buf, buf + skip, filled - skip);
                filled -= skip;
            }
            if (filled < 1024 && !eof) continue;
            long consumed = NeAACDecInit(haac, buf, (unsigned long)filled, &sr, &ch);
            if (consumed < 0) {
                if (filled > 1) { memmove(buf, buf + 1, filled - 1); filled--; }
                else filled = 0;
                continue;
            }
            if ((size_t)consumed > 0) {
                size_t c = (size_t)consumed;
                if (c >= filled) filled = 0;
                else { memmove(buf, buf + c, filled - c); filled -= c; }
            }
            if (sr < 8000 || sr > 96000) sr = 44100;
            eq_calc_coeffs((int)sr);
            inited = 1;
            fprintf(stderr, "atri-mp3dec: AAC initialized (%lu Hz, %u ch)\n", sr, (unsigned)ch);
            continue;
        }

        if (filled < 7 && !eof) continue;
        NeAACDecFrameInfo hinfo;
        memset(&hinfo, 0, sizeof(hinfo));
        void *pcm_ptr = NeAACDecDecode(haac, &hinfo, buf, (unsigned long)filled);
        size_t consume = (size_t)hinfo.bytesconsumed;
        if (consume == 0) {
            if (hinfo.error != 0) {
                consume = 1;
            } else if (!eof && filled < INBUF_SZ) {
                ssize_t n = read(STDIN_FILENO, buf + filled, INBUF_SZ - filled);
                if (n > 0) { filled += (size_t)n; continue; }
                if (n == 0) { eof = 1; continue; }
                if (errno == EINTR) continue;
                break;
            } else {
                consume = 1;
            }
        }
        if (consume >= filled) filled = 0;
        else { memmove(buf, buf + consume, filled - consume); filled -= consume; }

        if (hinfo.error != 0 || !pcm_ptr || hinfo.samples == 0 || hinfo.channels == 0) {
            continue;
        }
        unsigned long out_sr = hinfo.samplerate ? hinfo.samplerate : sr;
        int out_ch = (int)hinfo.channels;
        int frame_samples = (int)(hinfo.samples / (unsigned long)out_ch);
        if (frame_samples <= 0 || frame_samples > 8192) continue;

        int16_t *pcm_i16 = (int16_t *)pcm_ptr;
        const int16_t *out = dsp_process_frame(dsp, pcm_i16, frame_samples, out_ch, (int)out_sr, stereo_scratch);
        emit_pcm_44100(out, frame_samples, (int)out_sr, &rs, aec_fd, aec_addr);
        wrote_pcm = 1;
    }

    NeAACDecClose(haac);
    unlink(AUDIO_ENV_FILE);
    if (fflush(stdout) != 0) return 1;
    return wrote_pcm ? 0 : 1;
}

int main(int argc, char **argv) {
    if (argc == 3 && strcmp(argv[1], "--alsa-daemon") == 0) {
        return run_alsa_daemon(argv[2]);
    }
    uint64_t skip_samples = 0;
    int force_aac = 0;
    if (argc == 2 && strcmp(argv[1], "--aac") == 0) {
        force_aac = 1;
    } else if (argc != 1) {
        char *end = NULL;
        if (argc != 3 || strcmp(argv[1], "--skip-samples") != 0 ||
            argv[2][0] < '0' || argv[2][0] > '9') {
            fprintf(stderr, "Usage: atri-mp3dec [--aac | --skip-samples N | --alsa-daemon CTRL_SOCK]\n");
            return 2;
        }
        errno = 0;
        skip_samples = strtoull(argv[2], &end, 10);
        if (errno || *end != '\0') return 2;
    }
    static uint8_t buf[INBUF_SZ];
    static mp3d_sample_t pcm[MINIMP3_MAX_SAMPLES_PER_FRAME];
    static int16_t stereo_scratch[MINIMP3_MAX_SAMPLES_PER_FRAME * 2];
    mp3dec_t mp3d;
    mp3dec_init(&mp3d);
    eq_calc_coeffs(44100);
    dsp_state_t dsp;
    dsp_reset(&dsp);

    int aec_fd = socket(AF_UNIX, SOCK_DGRAM, 0);
    struct sockaddr_un aec_addr;
    memset(&aec_addr, 0, sizeof(aec_addr));
    aec_addr.sun_family = AF_UNIX;
    strncpy(aec_addr.sun_path, AEC_REF_SOCK, sizeof(aec_addr.sun_path) - 1);

    size_t filled = 0;
    int eof = 0;
    int need_more = 0;
    int wrote_pcm = 0;
    int codec_decided = (skip_samples > 0); /* --skip-samples is always MP3 */

    /* Read initial probe chunk to auto-detect ADTS AAC / HE-AAC (AAC+) vs MP3. */
    if (!codec_decided) {
        if (force_aac) {
            return run_aac_stream(buf, filled, eof, &dsp, aec_fd, &aec_addr);
        }
        while (!eof && filled < MP3_READ_AHEAD) {
            ssize_t n = read(STDIN_FILENO, buf + filled, INBUF_SZ - filled);
            if (n < 0) {
                if (errno == EINTR) continue;
                perror("Reading audio input");
                return 1;
            }
            if (n == 0) eof = 1;
            else filled += (size_t)n;
        }
        /* Skip leading ID3v2 tag if present before probing sync word */
        size_t id3_len = id3v2_tag_len(buf, filled);
        while (id3_len > 0) {
            if (id3_len <= filled) {
                memmove(buf, buf + id3_len, filled - id3_len);
                filled -= id3_len;
                break;
            }
            id3_len -= filled;
            filled = 0;
            if (eof) break;
            ssize_t n = read(STDIN_FILENO, buf, INBUF_SZ);
            if (n <= 0) { eof = 1; break; }
            filled = (size_t)n;
        }
        if (filled >= 7) {
            size_t flen = 0;
            size_t probe_lim = filled < 512 ? filled : 512;
            for (size_t i = 0; i + 7 <= probe_lim; i++) {
                if (is_adts_header(buf + i, filled - i, &flen)) {
                    if (i > 0) {
                        memmove(buf, buf + i, filled - i);
                        filled -= i;
                    }
                    fprintf(stderr, "atri-mp3dec: detected ADTS AAC/AAC+ stream\n");
                    return run_aac_stream(buf, filled, eof, &dsp, aec_fd, &aec_addr);
                }
                /* If we hit a valid MP3 sync first, keep MP3 decoder. */
                if (buf[i] == 0xFF && (buf[i + 1] & 0xE0) == 0xE0 && (buf[i + 1] & 0x06) != 0x00) {
                    break;
                }
            }
        }
        codec_decided = 1;
    }

    while (!eof || filled > 0) {
        if (!eof && (need_more || filled < MP3_READ_AHEAD)) {
            ssize_t n = read(STDIN_FILENO, buf + filled, INBUF_SZ - filled);
            if (n < 0) {
                if (errno == EINTR) continue;
                perror("Reading MP3 input");
                return 1;
            }
            eof = n == 0;
            if (n > 0) filled += (size_t)n;
            need_more = 0;
            if (!eof && filled < MP3_READ_AHEAD) continue;
        }
        if (filled == 0) break;
        mp3dec_frame_info_t info = {0};
        int samples = mp3dec_decode_frame(&mp3d, buf, (int)filled, pcm, &info);
        if (!eof && !samples && info.hz == 0 && (size_t)info.frame_bytes == filled) {
            if (filled > MP3_SYNC_TAIL) {
                memmove(buf, buf + filled - MP3_SYNC_TAIL, MP3_SYNC_TAIL);
                filled = MP3_SYNC_TAIL;
            }
            need_more = 1;
            continue;
        }
        if (info.frame_bytes > 0) {
            size_t consume = (size_t)info.frame_bytes;
            if (consume >= filled) filled = 0;
            else {
                memmove(buf, buf + consume, filled - consume);
                filled -= consume;
            }
        } else if (eof) {
            break;
        } else {
            if (filled >= INBUF_SZ) {
                memmove(buf, buf + 1, filled - 1);
                filled--;
            }
            need_more = 1;
            continue;
        }
        if (skip_samples && info.layer == 3 && info.hz > 0) {
            const uint64_t frames = info.hz >= 32000 ? 1152 : 576;
            const uint64_t discard = skip_samples < frames ? skip_samples : frames;
            skip_samples -= discard;
            if (discard >= (uint64_t)samples) continue;
            samples -= (int)discard;
            memmove(pcm, pcm + discard * (size_t)info.channels,
                    (size_t)samples * (size_t)info.channels * sizeof(*pcm));
        }
        if (samples > 0) {
            const int16_t *out = dsp_process_frame(&dsp, pcm, samples, info.channels, info.hz, stereo_scratch);
            wrote_pcm = 1;
            send_aec_ref(aec_fd, &aec_addr, out, (size_t)samples, 44100.0);
            fwrite(out, sizeof(int16_t), (size_t)samples * 2, stdout);
        }
    }
    unlink(AUDIO_ENV_FILE);
    if (fflush(stdout) != 0) return 1;
    return wrote_pcm ? 0 : 1;
}
