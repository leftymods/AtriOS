/*
 * atri_oww_host.c - Native streaming openWakeWord ONNX host for AtriOS (aarch64)
 *
 * Drop-in IPC compatible with atri-spotter-host:
 *   stdin : raw 16 kHz mono S16_LE PCM
 *   stdout: "READY\n" on startup, "HIT <phrase>\n" on wake-word detection
 *
 * Loads /usr/lib/atrios/libonnxruntime.so (v1.14.1+) via dlopen() and runs:
 *   1. melspectrogram.onnx : [1, 1760] -> [1, 1, 8, 32] (every 80ms / 1280 new samples)
 *   2. embedding_model.onnx: [1, 76, 32, 1] -> [1, 1, 1, 96]
 *   3. atri.onnx           : [1, 16, 96] -> [1, 1] (sigmoid prob)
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

#define OWW_STEP_SAMPLES 1280
#define OWW_CTX_SAMPLES  480
#define OWW_MEL_INPUT    (OWW_CTX_SAMPLES + OWW_STEP_SAMPLES) /* 1760 -> 8 mel frames */
#define OWW_MEL_STEP     8
#define OWW_MEL_FRAMES   76
#define OWW_MEL_BINS     32
#define OWW_EMB_FRAMES   16
#define OWW_EMB_DIM      96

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
    return 0.50f;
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

int main(void) {
    const char *model_dir = getenv("ATRI_SPOTTER_MODEL_DIR");
    if (!model_dir || !model_dir[0]) model_dir = getenv("ATRI_OWW_MODEL_DIR");
    if (!model_dir || !model_dir[0]) model_dir = "/usr/share/atrios/models/oww";

    const char *phrase = getenv("ATRI_OWW_PHRASE");
    if (!phrase || !phrase[0]) phrase = "атри";

    float threshold = read_threshold(model_dir);

    void *dl = dlopen("/usr/lib/atrios/libonnxruntime.so", RTLD_NOW);
    if (!dl) dl = dlopen("/usr/lib/atrios/piper/libonnxruntime.so.1.14.1", RTLD_NOW);
    if (!dl) dl = dlopen("libonnxruntime.so", RTLD_NOW);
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
    g_ort->SetIntraOpNumThreads(opts, 1);
    g_ort->SetInterOpNumThreads(opts, 1);
    g_ort->SetSessionGraphOptimizationLevel(opts, ORT_ENABLE_BASIC);
    if (ort_check(g_ort->CreateCpuMemoryInfo(OrtArenaAllocator, OrtMemTypeDefault, &mem), "CreateCpuMemoryInfo")) return 1;

    char p_mel[512], p_emb[512], p_cls[512];
    snprintf(p_mel, sizeof(p_mel), "%s/melspectrogram.onnx", model_dir);
    snprintf(p_emb, sizeof(p_emb), "%s/embedding_model.onnx", model_dir);
    snprintf(p_cls, sizeof(p_cls), "%s/atri.onnx", model_dir);

    OrtSession *s_mel = NULL, *s_emb = NULL, *s_cls = NULL;
    if (ort_check(g_ort->CreateSession(env, p_mel, opts, &s_mel), "Load melspectrogram.onnx")) return 1;
    if (ort_check(g_ort->CreateSession(env, p_emb, opts, &s_emb), "Load embedding_model.onnx")) return 1;
    if (ort_check(g_ort->CreateSession(env, p_cls, opts, &s_cls), "Load atri.onnx")) return 1;

    /* Streaming buffers */
    float pcm_win[OWW_MEL_INPUT];
    memset(pcm_win, 0, sizeof(pcm_win));
    float mel_buf[OWW_MEL_FRAMES * OWW_MEL_BINS];
    memset(mel_buf, 0, sizeof(mel_buf));
    float emb_buf[OWW_EMB_FRAMES * OWW_EMB_DIM];
    memset(emb_buf, 0, sizeof(emb_buf));

    int64_t mel_in_shape[2] = {1, OWW_MEL_INPUT};
    int64_t emb_in_shape[4] = {1, OWW_MEL_FRAMES, OWW_MEL_BINS, 1};
    int64_t cls_in_shape[3] = {1, OWW_EMB_FRAMES, OWW_EMB_DIM};

    const char *mel_in_names[1] = {"input"};
    const char *mel_out_names[1] = {"output"};
    const char *emb_in_names[1] = {"input_1"};
    const char *emb_out_names[1] = {"conv2d_19"};
    const char *cls_in_names[1] = {"input"};
    const char *cls_out_names[1] = {"output"};

    OrtValue *t_mel_in = NULL, *t_emb_in = NULL, *t_cls_in = NULL;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(mem, pcm_win, sizeof(pcm_win), mel_in_shape, 2, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_mel_in), "t_mel_in")) return 1;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(mem, mel_buf, sizeof(mel_buf), emb_in_shape, 4, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_emb_in), "t_emb_in")) return 1;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(mem, emb_buf, sizeof(emb_buf), cls_in_shape, 3, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_cls_in), "t_cls_in")) return 1;

    /* Ready handshake */
    fputs("READY\n", stdout);
    fflush(stdout);

    int16_t raw_step[OWW_STEP_SAMPLES];
    int mel_filled = 0;
    int emb_filled = 0;
    int cooldown = 0;

    /* Streaming speech-gated AGC so quiet/far-field speech reaches optimal mel level (~4500 RMS)
     * without amplifying room noise during silence, plus idle silence gate to save CPU. */
    float noise_floor = 80.0f;
    float cur_gain = 2.5f;
    int silence_frames = 0;
    int th_reload_tick = 0;

    while (1) {
        ssize_t n = read_full(STDIN_FILENO, raw_step, sizeof(raw_step));
        if (n < (ssize_t)sizeof(raw_step)) break;

        if (++th_reload_tick >= 25) {
            th_reload_tick = 0;
            float next_th = read_threshold(model_dir);
            if (fabsf(next_th - threshold) > 0.005f) {
                fprintf(stderr, "[atri-oww-host] live threshold reload: %.2f -> %.2f\n", threshold, next_th);
                fflush(stderr);
                threshold = next_th;
            }
        }

        double sum_sq = 0.0;
        for (int i = 0; i < OWW_STEP_SAMPLES; i++) {
            double s = (double)raw_step[i];
            sum_sq += s * s;
        }
        float raw_rms = (float)sqrt(sum_sq / (double)OWW_STEP_SAMPLES);

        if (raw_rms < noise_floor) {
            noise_floor = noise_floor * 0.90f + raw_rms * 0.10f;
        } else if (raw_rms < noise_floor * 2.0f) {
            noise_floor = noise_floor * 0.992f + raw_rms * 0.008f;
        }
        if (noise_floor < 20.0f) noise_floor = 20.0f;
        if (noise_floor > 800.0f) noise_floor = 800.0f;

        float speech_gate = noise_floor * 1.28f;
        if (speech_gate < 82.0f) speech_gate = 82.0f;

        float prev_gain = cur_gain;
        float target_gain;
        if (raw_rms > speech_gate) {
            silence_frames = 0;
            target_gain = 4500.0f / raw_rms;
            if (target_gain < 1.0f) target_gain = 1.0f;
            if (target_gain > 20.0f) target_gain = 20.0f;
            float alpha = (target_gain > cur_gain) ? 0.68f : 0.50f;
            cur_gain = cur_gain + alpha * (target_gain - cur_gain);
        } else {
            if (silence_frames < 1000) silence_frames++;
            target_gain = 2.5f;
            cur_gain = cur_gain + 0.12f * (target_gain - cur_gain);
        }

        /* Shift 480-sample overlap context left, append 1280 AGC-scaled float32 samples */
        memmove(pcm_win, pcm_win + OWW_STEP_SAMPLES, OWW_CTX_SAMPLES * sizeof(float));
        float gain_step = (cur_gain - prev_gain) / (float)OWW_STEP_SAMPLES;
        for (int i = 0; i < OWW_STEP_SAMPLES; i++) {
            float g = prev_gain + gain_step * (float)i;
            float v = (float)raw_step[i] * g;
            if (v > 32767.0f) v = 32767.0f;
            else if (v < -32768.0f) v = -32768.0f;
            pcm_win[OWW_CTX_SAMPLES + i] = v;
        }

        /* 1. Mel spectrogram: [1, 1760] -> [1, 1, 8, 32] */
        OrtValue *t_mel_out = NULL;
        if (ort_check(g_ort->Run(s_mel, NULL, mel_in_names, (const OrtValue *const *)&t_mel_in, 1, mel_out_names, 1, &t_mel_out), "Run mel")) {
            continue;
        }
        float *mel_ptr = NULL;
        g_ort->GetTensorMutableData(t_mel_out, (void **)&mel_ptr);
        memmove(mel_buf, mel_buf + OWW_MEL_STEP * OWW_MEL_BINS, (OWW_MEL_FRAMES - OWW_MEL_STEP) * OWW_MEL_BINS * sizeof(float));
        float *dst_mel = mel_buf + (OWW_MEL_FRAMES - OWW_MEL_STEP) * OWW_MEL_BINS;
        for (int i = 0; i < OWW_MEL_STEP * OWW_MEL_BINS; i++) {
            dst_mel[i] = mel_ptr[i] * 0.1f + 2.0f;
        }
        g_ort->ReleaseValue(t_mel_out);

        mel_filled += OWW_MEL_STEP;
        if (mel_filled < OWW_MEL_FRAMES) continue;

        /* Idle CPU saver: after >2.0s of pure room silence, skip heavy embedding+classifier ONNX runs */
        if (silence_frames >= 25) {
            if (cooldown > 0) cooldown--;
            continue;
        }

        /* 2. Speech embedding: [1, 76, 32, 1] -> [1, 1, 1, 96] */
        OrtValue *t_emb_out = NULL;
        if (ort_check(g_ort->Run(s_emb, NULL, emb_in_names, (const OrtValue *const *)&t_emb_in, 1, emb_out_names, 1, &t_emb_out), "Run emb")) {
            continue;
        }
        float *emb_ptr = NULL;
        g_ort->GetTensorMutableData(t_emb_out, (void **)&emb_ptr);
        memmove(emb_buf, emb_buf + OWW_EMB_DIM, (OWW_EMB_FRAMES - 1) * OWW_EMB_DIM * sizeof(float));
        memcpy(emb_buf + (OWW_EMB_FRAMES - 1) * OWW_EMB_DIM, emb_ptr, OWW_EMB_DIM * sizeof(float));
        g_ort->ReleaseValue(t_emb_out);

        if (emb_filled < OWW_EMB_FRAMES) {
            emb_filled++;
            if (emb_filled < OWW_EMB_FRAMES) continue;
        }

        if (cooldown > 0) {
            cooldown--;
            continue;
        }

        /* 3. Wake-word classifier: [1, 16, 96] -> [1, 1] */
        OrtValue *t_cls_out = NULL;
        if (ort_check(g_ort->Run(s_cls, NULL, cls_in_names, (const OrtValue *const *)&t_cls_in, 1, cls_out_names, 1, &t_cls_out), "Run cls")) {
            continue;
        }
        float *prob_ptr = NULL;
        g_ort->GetTensorMutableData(t_cls_out, (void **)&prob_ptr);
        float prob = prob_ptr ? prob_ptr[0] : 0.0f;
        g_ort->ReleaseValue(t_cls_out);

        if (prob >= 0.25f) {
            fprintf(stderr, "[atri-oww-host] prob=%.3f th=%.2f raw_rms=%.0f gain=%.2f noise=%.0f\n",
                    prob, threshold, raw_rms, cur_gain, noise_floor);
            fflush(stderr);
        }

        if (prob >= threshold) {
            fprintf(stdout, "HIT %s\n", phrase);
            fflush(stdout);
            cooldown = 9; /* ~0.72s refractory period; keep emb_buf warm for instant re-trigger */
        }
    }

    g_ort->ReleaseValue(t_cls_in);
    g_ort->ReleaseValue(t_emb_in);
    g_ort->ReleaseValue(t_mel_in);
    g_ort->ReleaseSession(s_cls);
    g_ort->ReleaseSession(s_emb);
    g_ort->ReleaseSession(s_mel);
    g_ort->ReleaseMemoryInfo(mem);
    g_ort->ReleaseSessionOptions(opts);
    g_ort->ReleaseEnv(env);
    dlclose(dl);
    return 0;
}
