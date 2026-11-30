#define MINIMP3_IMPLEMENTATION
#include "minimp3.h"
#include <errno.h>
#include <math.h>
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
static long g_eq_nsec = -1;
static time_t g_eq_mtime = 0;
static int g_eq_sr = 44100;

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
        /* Pronounced 1.35x musical shelf/peak response */
        float A = powf(10.f, (db * 1.35f) / 40.f);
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
    g_eq_headroom = (max_boost > 2.f) ? powf(10.f, -max_boost * 0.025f) : 1.0f;
}

static void eq_reload_if_changed(int sr) {
    struct stat st;
    if (stat(EQ_CONFIG_FILE, &st) != 0) {
        g_eq_enabled = 0;
        return;
    }
    if (st.st_ino == g_eq_ino && st.st_mtime == g_eq_mtime && st.st_mtim.tv_nsec == g_eq_nsec && sr == g_eq_sr) return;
    g_eq_ino = st.st_ino;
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
 * YMusic sends atri-mp3dec output to aplay at 44100 Hz. The AEC reference socket
 * contract is 48 kHz stereo (the capture front-end downsamples by 3 to 16 kHz,
 * matching the mic path). Resample the exact PCM sent to aplay as if it were
 * 44.1 kHz; using MP3 frame info.hz here drifts against the fixed-rate sink.
 */
#define AEC_REF_SINK_RATE 44100.0
#define AEC_REF_RATE 48000.0
#define AEC_REF_MAX_FRAMES 4096
static int16_t g_aec_ref_resampled[AEC_REF_MAX_FRAMES * 2];
static double g_aec_ref_phase;
static int16_t g_aec_ref_prev[2];
static int g_aec_ref_resampler_ready;

static size_t resample_aec_reference(const int16_t *stereo, size_t n_frames) {
    if (!stereo || n_frames == 0) return 0;
    const double step = AEC_REF_RATE / AEC_REF_SINK_RATE;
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

static void send_aec_ref(int fd, const struct sockaddr_un *addr, const int16_t *stereo, size_t n_frames) {
    if (fd < 0 || n_frames == 0) return;
    size_t frames = resample_aec_reference(stereo, n_frames);
    const uint8_t *p = (const uint8_t *)g_aec_ref_resampled;
    size_t rem = frames * 4;
    while (rem > 0) {
        size_t chunk = (rem > 4096) ? 4096 : rem;
        (void)sendto(fd, p, chunk, MSG_DONTWAIT, (const struct sockaddr *)addr, sizeof(*addr));
        p += chunk;
        rem -= chunk;
    }
}

int main(int argc, char **argv) {
    uint64_t skip_samples = 0;
    if (argc != 1) {
        char *end = NULL;
        if (argc != 3 || strcmp(argv[1], "--skip-samples") != 0 ||
            argv[2][0] < '0' || argv[2][0] > '9') {
            fprintf(stderr, "Usage: atri-mp3dec [--skip-samples N]\n");
            return 2;
        }
        errno = 0;
        skip_samples = strtoull(argv[2], &end, 10);
        if (errno || *end != '\0') return 2;
    }
    static uint8_t buf[INBUF_SZ];
    static mp3d_sample_t pcm[MINIMP3_MAX_SAMPLES_PER_FRAME];
    mp3dec_t mp3d;
    mp3dec_init(&mp3d);
    eq_calc_coeffs(44100);

    int aec_fd = socket(AF_UNIX, SOCK_DGRAM, 0);
    struct sockaddr_un aec_addr;
    memset(&aec_addr, 0, sizeof(aec_addr));
    aec_addr.sun_family = AF_UNIX;
    strncpy(aec_addr.sun_path, AEC_REF_SOCK, sizeof(aec_addr.sun_path) - 1);

    size_t filled = 0;
    int eof = 0;
    int need_more = 0;
    int wrote_pcm = 0;
    float cur_gain = 1.0f;
    unsigned int frame_cnt = 0;
    int ducked = 0;
    float lp_bass = 0.0f;
    float lp_mid = 0.0f;
    float prev_x = 0.0f;
    float smooth_bass = 0.0f;
    float smooth_mid = 0.0f;
    float smooth_high = 0.0f;
    float smooth_eng = 0.0f;
    float avg_bass = 0.0f;
    float avg_eng = 0.0f;
    float smooth_beat = 0.0f;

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
            // Preserve possible split headers and their following frames when
            // the sync scan reaches the end of the bytes received so far.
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
            // Seeking begins before the target so the MP3 bit reservoir can
            // fill. Even a preroll frame with no PCM advances the timeline.
            const uint64_t frames = info.hz >= 32000 ? 1152 : 576;
            const uint64_t discard = skip_samples < frames ? skip_samples : frames;
            skip_samples -= discard;
            if (discard >= (uint64_t)samples) continue;
            samples -= (int)discard;
            memmove(pcm, pcm + discard * (size_t)info.channels,
                    (size_t)samples * (size_t)info.channels * sizeof(*pcm));
        }
        if (samples > 0) {
            int ch = (info.channels == 1) ? 1 : info.channels;
            int total = samples * ch;
            eq_reload_if_changed(info.hz > 0 ? info.hz : 44100);

            /* Apply live 5-band stereo EQ before envelope & playback */
            if (g_eq_enabled) {
                for (int i = 0; i < samples; i++) {
                    for (int c = 0; c < ch && c < 2; c++) {
                        float x = (float)pcm[i * ch + c] * g_eq_headroom;
                        for (int b = 0; b < 5; b++) {
                            float y = g_eq[b].b0 * x + g_eq[b].z1[c];
                            g_eq[b].z1[c] = g_eq[b].b1 * x - g_eq[b].a1 * y + g_eq[b].z2[c];
                            g_eq[b].z2[c] = g_eq[b].b2 * x - g_eq[b].a2 * y;
                            x = y;
                        }
                        if (x > 32767.f) x = 32767.f;
                        else if (x < -32768.f) x = -32768.f;
                        pcm[i * ch + c] = (int16_t)x;
                    }
                }
            }

            // 4-band full-spectrum + beat transient analyzer for Vibe shader
            double sum_bass = 0.0, sum_mid = 0.0, sum_high = 0.0, sum_all = 0.0;
            const float alpha_bass = 0.036f;
            const float alpha_mid = 0.28f;
            for (int i = 0; i < total; i += ch) {
                float x = (float)pcm[i] / 32768.0f;
                lp_bass += alpha_bass * (x - lp_bass);
                lp_mid += alpha_mid * (x - lp_mid);
                float mid = lp_mid - lp_bass;
                float high = (x - lp_mid) * 0.7f + (x - prev_x) * 0.3f;
                prev_x = x;
                sum_bass += (double)(lp_bass * lp_bass);
                sum_mid += (double)(mid * mid);
                sum_high += (double)(high * high);
                sum_all += (double)(x * x);
            }
            float inv_n = (samples > 0) ? (1.0f / (float)samples) : 1.0f;
            float bass = fminf(1.0f, sqrtf((float)sum_bass * inv_n) * 4.0f);
            float mid = fminf(1.0f, sqrtf((float)sum_mid * inv_n) * 3.8f);
            float high = fminf(1.0f, sqrtf((float)sum_high * inv_n) * 5.2f);
            float eng = fminf(1.0f, sqrtf((float)sum_all * inv_n) * 3.0f);
            smooth_bass = smooth_bass * 0.50f + bass * 0.50f;
            smooth_mid = smooth_mid * 0.52f + mid * 0.48f;
            smooth_high = smooth_high * 0.45f + high * 0.55f;
            smooth_eng = smooth_eng * 0.55f + eng * 0.45f;
            avg_bass = avg_bass * 0.92f + bass * 0.08f;
            avg_eng = avg_eng * 0.92f + eng * 0.08f;
            float flux = fmaxf(0.0f, (bass - avg_bass) * 3.2f + (eng - avg_eng) * 1.8f);
            float beat = fminf(1.0f, flux);
            smooth_beat = (beat > smooth_beat) ? beat : (smooth_beat * 0.78f);

            if ((frame_cnt & 3u) == 0u) {
                FILE *fp = fopen(AUDIO_ENV_TMP, "w");
                if (fp) {
                    fprintf(fp, "{\"b\":%.2f,\"v\":%.2f,\"h\":%.2f,\"e\":%.2f,\"p\":%.2f}\n",
                        smooth_bass, smooth_mid, smooth_high, smooth_eng, smooth_beat);
                    fclose(fp);
                    rename(AUDIO_ENV_TMP, AUDIO_ENV_FILE);
                }
            }

            if ((frame_cnt++ & 1u) == 0u) {
                ducked = (access(DUCK_FLAG_FILE, F_OK) == 0) ? 1 : 0;
            }
            float target = ducked ? 0.35f : 1.0f;
            if (cur_gain != target || cur_gain < 0.999f) {
                float step = (target - cur_gain) / (float)(total > 0 ? total : 1);
                for (int i = 0; i < total; i++) {
                    cur_gain += step;
                    int32_t v = (int32_t)((float)pcm[i] * cur_gain);
                    if (v > 32767) v = 32767;
                    else if (v < -32768) v = -32768;
                    pcm[i] = (int16_t)v;
                }
                cur_gain = target;
            }
            wrote_pcm = 1;
            if (info.channels == 1) {
                static int16_t stereo[MINIMP3_MAX_SAMPLES_PER_FRAME * 2];
                for (int i = 0; i < samples; i++) {
                    stereo[2 * i] = pcm[i];
                    stereo[2 * i + 1] = pcm[i];
                }
                send_aec_ref(aec_fd, &aec_addr, stereo, (size_t)samples);
                fwrite(stereo, sizeof(int16_t), (size_t)samples * 2, stdout);
            } else {
                send_aec_ref(aec_fd, &aec_addr, pcm, (size_t)samples);
                fwrite(pcm, sizeof(int16_t), (size_t)samples * (size_t)info.channels, stdout);
            }
        }
    }
    unlink(AUDIO_ENV_FILE);
    if (fflush(stdout) != 0) return 1;
    return wrote_pcm ? 0 : 1;
}
