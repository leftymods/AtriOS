/*
 * atri_sherpa_host.c - Streaming Russian KWS host using OpenStation's
 * Sherpa-ONNX transducer (ru-vosk-small) on Linux aarch64 glibc.
 *
 * Protocol (identical to atri-oww-host / atri-spotter-host):
 *   - Reads 16 kHz mono S16_LE PCM from stdin
 *   - Writes "READY\n" on stdout when loaded
 *   - Writes "HIT <keyword>\n" immediately when a keyword triggers
 *   - Writes "ERROR <msg>\n" on fatal error
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "third_party/sherpa_onnx/c-api.h"

#define SAMPLE_RATE 16000
#define CHUNK_SAMPLES 640 /* 40ms chunks for low-latency KWS */

typedef const SherpaOnnxKeywordSpotter *(*FnCreateKws)(const SherpaOnnxKeywordSpotterConfig *);
typedef void (*FnDestroyKws)(const SherpaOnnxKeywordSpotter *);
typedef const SherpaOnnxOnlineStream *(*FnCreateStream)(const SherpaOnnxKeywordSpotter *);
typedef void (*FnDestroyStream)(const SherpaOnnxOnlineStream *);
typedef void (*FnAcceptWave)(const SherpaOnnxOnlineStream *, int32_t, const float *, int32_t);
typedef int32_t (*FnIsReady)(const SherpaOnnxKeywordSpotter *, const SherpaOnnxOnlineStream *);
typedef void (*FnDecode)(const SherpaOnnxKeywordSpotter *, const SherpaOnnxOnlineStream *);
typedef void (*FnReset)(const SherpaOnnxKeywordSpotter *, const SherpaOnnxOnlineStream *);
typedef const SherpaOnnxKeywordResult *(*FnGetResult)(const SherpaOnnxKeywordSpotter *, const SherpaOnnxOnlineStream *);
typedef void (*FnDestroyResult)(const SherpaOnnxKeywordResult *);

static void *load_sym(void *h, const char *name) {
    void *p = dlsym(h, name);
    if (!p) {
        fprintf(stdout, "ERROR missing symbol %s\n", name);
        fflush(stdout);
    }
    return p;
}

int main(void) {
    const char *lib_path = getenv("ATRI_SHERPA_LIB");
    if (!lib_path || !*lib_path) {
        lib_path = "/usr/lib/atrios/sherpa/libsherpa-onnx-c-api.so";
    }
    const char *model_dir = getenv("ATRI_SPOTTER_MODEL_DIR");
    if (!model_dir || !*model_dir) {
        model_dir = "/usr/share/atrios/models/sherpa/ru-vosk-small";
    }
    const char *mode = getenv("ATRI_SHERPA_MODE");
    int is_cmd = (mode && strcmp(mode, "command") == 0);

    const char *env_th = getenv("ATRI_SHERPA_THRESHOLD");
    float threshold = (env_th && *env_th) ? (float)atof(env_th) : 0.15f;
    if (threshold < 0.02f) threshold = 0.02f;
    if (threshold > 0.90f) threshold = 0.90f;

    const char *env_sc = getenv("ATRI_SHERPA_SCORE");
    float score = (env_sc && *env_sc) ? (float)atof(env_sc) : 1.5f;
    if (score < 0.1f) score = 0.1f;
    if (score > 5.0f) score = 5.0f;

    void *handle = dlopen(lib_path, RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        fprintf(stdout, "ERROR dlopen failed: %s\n", dlerror());
        fflush(stdout);
        return 1;
    }

    FnCreateKws fn_create = (FnCreateKws)load_sym(handle, "SherpaOnnxCreateKeywordSpotter");
    FnDestroyKws fn_destroy = (FnDestroyKws)load_sym(handle, "SherpaOnnxDestroyKeywordSpotter");
    FnCreateStream fn_create_stream = (FnCreateStream)load_sym(handle, "SherpaOnnxCreateKeywordStream");
    FnDestroyStream fn_destroy_stream = (FnDestroyStream)load_sym(handle, "SherpaOnnxDestroyOnlineStream");
    FnAcceptWave fn_accept = (FnAcceptWave)load_sym(handle, "SherpaOnnxOnlineStreamAcceptWaveform");
    FnIsReady fn_ready = (FnIsReady)load_sym(handle, "SherpaOnnxIsKeywordStreamReady");
    FnDecode fn_decode = (FnDecode)load_sym(handle, "SherpaOnnxDecodeKeywordStream");
    FnReset fn_reset = (FnReset)load_sym(handle, "SherpaOnnxResetKeywordStream");
    FnGetResult fn_result = (FnGetResult)load_sym(handle, "SherpaOnnxGetKeywordResult");
    FnDestroyResult fn_destroy_result = (FnDestroyResult)load_sym(handle, "SherpaOnnxDestroyKeywordResult");

    if (!fn_create || !fn_destroy || !fn_create_stream || !fn_destroy_stream ||
        !fn_accept || !fn_ready || !fn_decode || !fn_reset || !fn_result || !fn_destroy_result) {
        dlclose(handle);
        return 1;
    }

    char encoder[512], decoder[512], joiner[512], tokens[512], keywords[512];
    snprintf(encoder, sizeof(encoder), "%s/encoder.int8.onnx", model_dir);
    snprintf(decoder, sizeof(decoder), "%s/decoder.onnx", model_dir);
    snprintf(joiner, sizeof(joiner), "%s/joiner.int8.onnx", model_dir);
    snprintf(tokens, sizeof(tokens), "%s/tokens.txt", model_dir);
    snprintf(keywords, sizeof(keywords), "%s/%s", model_dir, is_cmd ? "keywords_cmd.txt" : "keywords_wake.txt");

    SherpaOnnxKeywordSpotterConfig cfg;
    memset(&cfg, 0, sizeof(cfg));
    cfg.feat_config.sample_rate = SAMPLE_RATE;
    cfg.feat_config.feature_dim = 80;
    cfg.model_config.transducer.encoder = encoder;
    cfg.model_config.transducer.decoder = decoder;
    cfg.model_config.transducer.joiner = joiner;
    cfg.model_config.tokens = tokens;
    cfg.model_config.num_threads = 2;
    cfg.model_config.provider = "cpu";
    cfg.model_config.debug = 0;
    cfg.max_active_paths = 4;
    cfg.num_trailing_blanks = 1;
    cfg.keywords_score = score;
    cfg.keywords_threshold = threshold;
    cfg.keywords_file = keywords;

    const SherpaOnnxKeywordSpotter *kws = fn_create(&cfg);
    if (!kws) {
        fprintf(stdout, "ERROR failed to create SherpaOnnxKeywordSpotter\n");
        fflush(stdout);
        dlclose(handle);
        return 1;
    }
    const SherpaOnnxOnlineStream *stream = fn_create_stream(kws);
    if (!stream) {
        fprintf(stdout, "ERROR failed to create SherpaOnnxOnlineStream\n");
        fflush(stdout);
        fn_destroy(kws);
        dlclose(handle);
        return 1;
    }

    fprintf(stdout, "READY\n");
    fflush(stdout);

    int16_t pcm[CHUNK_SAMPLES];
    float f32[CHUNK_SAMPLES];
    int cooldown_chunks = 0;

    while (1) {
        size_t got = fread(pcm, sizeof(int16_t), CHUNK_SAMPLES, stdin);
        if (got == 0) {
            break;
        }
        if (cooldown_chunks > 0) {
            cooldown_chunks--;
            continue;
        }
        for (size_t i = 0; i < got; i++) {
            f32[i] = (float)pcm[i] * (1.0f / 32768.0f);
        }
        fn_accept(stream, SAMPLE_RATE, f32, (int32_t)got);
        while (fn_ready(kws, stream)) {
            fn_decode(kws, stream);
            const SherpaOnnxKeywordResult *res = fn_result(kws, stream);
            if (res && res->keyword && res->keyword[0] != '\0') {
                fprintf(stdout, "HIT %s\n", res->keyword);
                fflush(stdout);
                fn_reset(kws, stream);
                cooldown_chunks = 18; /* ~720ms refractory guard */
                fn_destroy_result(res);
                break;
            }
            if (res) {
                fn_destroy_result(res);
            }
        }
    }

    fn_destroy_stream(stream);
    fn_destroy(kws);
    dlclose(handle);
    return 0;
}
