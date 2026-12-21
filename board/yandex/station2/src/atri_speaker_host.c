/*
 * atri_speaker_host.c - Resident ONNX Runtime speaker embedding host (WeSpeaker CAM++)
 *
 * Uses dlopen("libonnxruntime.so") with the bundled third_party/onnxruntime_c_api.h
 * (exact same pattern as atri_oww_host.c).
 *
 * Input:  16 kHz mono PCM16 (4-byte LE byte length + PCM16 bytes per request)
 * Output: 4-byte LE uint32 dim (512 on success, 0 on skip/error) + dim * float32 L2-normalized embedding
 *
 * Startup: prints "READY\n" on stdout once model is loaded.
 * Optional CLI: atri-speaker-host --bench <pcm16_file> [model_path]
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "third_party/onnxruntime_c_api.h"

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

#define SPK_SR          16000
#define SPK_WIN_LEN     400     /* 25 ms */
#define SPK_HOP_LEN     160     /* 10 ms */
#define SPK_FFT_SIZE    512
#define SPK_N_BINS      (SPK_FFT_SIZE / 2 + 1) /* 257 */
#define SPK_N_MELS      80
#define SPK_PRE_EMPH    0.97f
#define SPK_MIN_SAMPLES 6400    /* 0.4 s */
#define SPK_MAX_FRAMES  800     /* 8.0 s cap */
#define SPK_MAX_BYTES   (SPK_SR * 2 * 10)
#define SPK_DEFAULT_MODEL "/usr/share/atrios/models/speaker/campplus.onnx"

static const OrtApi *g_ort = NULL;

static int ort_check(OrtStatus *st, const char *ctx) {
    if (!st) return 0;
    const char *msg = g_ort->GetErrorMessage(st);
    fprintf(stderr, "[atri-speaker-host] ORT error (%s): %s\n", ctx, msg ? msg : "unknown");
    fflush(stderr);
    g_ort->ReleaseStatus(st);
    return -1;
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

static ssize_t write_full(int fd, const void *buf, size_t n) {
    const uint8_t *p = (const uint8_t *)buf;
    size_t sent = 0;
    while (sent < n) {
        ssize_t w = write(fd, p + sent, n - sent);
        if (w <= 0) return -1;
        sent += (size_t)w;
    }
    return (ssize_t)sent;
}

/* Radix-2 iterative FFT (N = 512) */
static void fft512(float *re, float *im) {
    const int N = SPK_FFT_SIZE;
    for (int i = 1, j = 0; i < N; i++) {
        int bit = N >> 1;
        for (; j & bit; bit >>= 1) j ^= bit;
        j ^= bit;
        if (i < j) {
            float tr = re[i]; re[i] = re[j]; re[j] = tr;
            float ti = im[i]; im[i] = im[j]; im[j] = ti;
        }
    }
    for (int len = 2; len <= N; len <<= 1) {
        float ang = -2.0f * (float)M_PI / (float)len;
        float wlen_r = cosf(ang), wlen_i = sinf(ang);
        for (int i = 0; i < N; i += len) {
            float wr = 1.0f, wi = 0.0f;
            for (int j = 0; j < len / 2; j++) {
                float ur = re[i + j], ui = im[i + j];
                float vr = re[i + j + len / 2] * wr - im[i + j + len / 2] * wi;
                float vi = re[i + j + len / 2] * wi + im[i + j + len / 2] * wr;
                re[i + j] = ur + vr;
                im[i + j] = ui + vi;
                re[i + j + len / 2] = ur - vr;
                im[i + j + len / 2] = ui - vi;
                float nwr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = nwr;
            }
        }
    }
}

typedef struct {
    float window[SPK_WIN_LEN];
    float mel_fb[SPK_N_MELS][SPK_N_BINS];
    int mel_lo[SPK_N_MELS];
    int mel_hi[SPK_N_MELS];
} FbankCtx;

static float hz_to_mel(float hz) { return 1127.0f * logf(1.0f + hz / 700.0f); }
static float mel_to_hz(float m)  { return 700.0f * (expf(m / 1127.0f) - 1.0f); }

static void fbank_init(FbankCtx *c) {
    memset(c, 0, sizeof(*c));
    /* Povey window (Kaldi standard for WeSpeaker CAM++) */
    for (int i = 0; i < SPK_WIN_LEN; i++) {
        float h = 0.5f - 0.5f * cosf(2.0f * (float)M_PI * (float)i / (float)(SPK_WIN_LEN - 1));
        c->window[i] = powf(h, 0.85f);
    }
    float m_lo = hz_to_mel(20.0f);
    float m_hi = hz_to_mel(7600.0f);
    float pts[SPK_N_MELS + 2];
    for (int i = 0; i < SPK_N_MELS + 2; i++) {
        float m = m_lo + (m_hi - m_lo) * (float)i / (float)(SPK_N_MELS + 1);
        pts[i] = mel_to_hz(m) * (float)SPK_FFT_SIZE / (float)SPK_SR;
    }
    for (int m = 0; m < SPK_N_MELS; m++) {
        float l = pts[m], mid = pts[m + 1], r = pts[m + 2];
        int lo = SPK_N_BINS, hi = 0;
        for (int k = 0; k < SPK_N_BINS; k++) {
            float fk = (float)k;
            float w = 0.0f;
            if (fk >= l && fk <= mid && mid > l) w = (fk - l) / (mid - l);
            else if (fk > mid && fk <= r && r > mid) w = (r - fk) / (r - mid);
            if (w > 0.0f) {
                c->mel_fb[m][k] = w;
                if (k < lo) lo = k;
                if (k + 1 > hi) hi = k + 1;
            }
        }
        c->mel_lo[m] = (lo < hi) ? lo : 0;
        c->mel_hi[m] = hi;
    }
}

/* Extracts [T, 80] Kaldi-style log-mel fbank with per-utterance CMN */
static int extract_fbank(const FbankCtx *c, const int16_t *pcm, int n_samps, float **out_feats) {
    if (n_samps < SPK_MIN_SAMPLES) return 0;
    int T = 1 + (n_samps - SPK_WIN_LEN) / SPK_HOP_LEN;
    if (T > SPK_MAX_FRAMES) T = SPK_MAX_FRAMES;
    if (T < 12) return 0;

    float *feats = (float *)malloc((size_t)T * SPK_N_MELS * sizeof(float));
    if (!feats) return 0;

    float re[SPK_FFT_SIZE], im[SPK_FFT_SIZE], power[SPK_N_BINS];
    double mean[SPK_N_MELS];
    memset(mean, 0, sizeof(mean));

    for (int t = 0; t < T; t++) {
        const int16_t *fr = pcm + t * SPK_HOP_LEN;
        /* DC removal */
        float dc = 0.0f;
        for (int i = 0; i < SPK_WIN_LEN; i++) dc += (float)fr[i];
        dc /= (float)SPK_WIN_LEN;

        float prev = ((float)fr[0] - dc);
        re[0] = (prev - SPK_PRE_EMPH * prev) * c->window[0];
        im[0] = 0.0f;
        for (int i = 1; i < SPK_WIN_LEN; i++) {
            float cur = (float)fr[i] - dc;
            re[i] = (cur - SPK_PRE_EMPH * prev) * c->window[i];
            im[i] = 0.0f;
            prev = cur;
        }
        for (int i = SPK_WIN_LEN; i < SPK_FFT_SIZE; i++) {
            re[i] = 0.0f;
            im[i] = 0.0f;
        }
        fft512(re, im);
        for (int k = 0; k < SPK_N_BINS; k++) {
            power[k] = re[k] * re[k] + im[k] * im[k];
        }
        float *row = feats + t * SPK_N_MELS;
        for (int m = 0; m < SPK_N_MELS; m++) {
            float acc = 0.0f;
            for (int k = c->mel_lo[m]; k < c->mel_hi[m]; k++) {
                acc += power[k] * c->mel_fb[m][k];
            }
            float v = logf(acc > 1.1920929e-7f ? acc : 1.1920929e-7f);
            row[m] = v;
            mean[m] += (double)v;
        }
    }
    /* Per-utterance cepstral mean normalization (CMN) */
    for (int m = 0; m < SPK_N_MELS; m++) mean[m] /= (double)T;
    for (int t = 0; t < T; t++) {
        float *row = feats + t * SPK_N_MELS;
        for (int m = 0; m < SPK_N_MELS; m++) {
            row[m] -= (float)mean[m];
        }
    }
    *out_feats = feats;
    return T;
}

static int run_embed(OrtSession *sess, OrtMemoryInfo *mem, const FbankCtx *ctx,
                     const int16_t *pcm, int n_samps, float *out_emb, int max_dim) {
    float *feats = NULL;
    int T = extract_fbank(ctx, pcm, n_samps, &feats);
    if (T <= 0 || !feats) return 0;

    int64_t in_shape[3] = {1, T, SPK_N_MELS};
    OrtValue *t_in = NULL;
    if (ort_check(g_ort->CreateTensorWithDataAsOrtValue(
            mem, feats, (size_t)T * SPK_N_MELS * sizeof(float),
            in_shape, 3, ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT, &t_in), "t_in")) {
        free(feats);
        return 0;
    }

    const char *in_names[1] = {"feats"};
    const char *out_names[1] = {"embs"};
    OrtValue *t_out = NULL;
    int dim = 0;
    if (ort_check(g_ort->Run(sess, NULL, in_names, (const OrtValue *const *)&t_in, 1,
                             out_names, 1, &t_out), "Run CAM++") == 0 && t_out) {
        OrtTensorTypeAndShapeInfo *info = NULL;
        size_t elem_cnt = 0;
        if (ort_check(g_ort->GetTensorTypeAndShape(t_out, &info), "GetShape") == 0) {
            if (ort_check(g_ort->GetTensorShapeElementCount(info, &elem_cnt), "GetElemCount")) elem_cnt = 0;
            g_ort->ReleaseTensorTypeAndShapeInfo(info);
        }
        float *ptr = NULL;
        if (elem_cnt > 0 && (int)elem_cnt <= max_dim &&
            ort_check(g_ort->GetTensorMutableData(t_out, (void **)&ptr), "GetData") == 0 && ptr) {
            double norm_sq = 0.0;
            for (size_t i = 0; i < elem_cnt; i++) {
                out_emb[i] = ptr[i];
                norm_sq += (double)ptr[i] * (double)ptr[i];
            }
            float inv = (norm_sq > 1e-12) ? (1.0f / (float)sqrt(norm_sq)) : 0.0f;
            for (size_t i = 0; i < elem_cnt; i++) out_emb[i] *= inv;
            dim = (int)elem_cnt;
        }
        g_ort->ReleaseValue(t_out);
    }
    g_ort->ReleaseValue(t_in);
    free(feats);
    return dim;
}

int main(int argc, char **argv) {
    int bench_mode = 0;
    const char *bench_pcm = NULL;
    const char *model_path = getenv("ATRI_SPEAKER_MODEL");
    if (!model_path || !model_path[0]) model_path = SPK_DEFAULT_MODEL;

    if (argc >= 3 && strcmp(argv[1], "--bench") == 0) {
        bench_mode = 1;
        bench_pcm = argv[2];
        if (argc >= 4) model_path = argv[3];
    }

    if (access(model_path, R_OK) != 0) {
        fprintf(stderr, "[atri-speaker-host] missing model: %s\n", model_path);
        return 1;
    }

    void *lib = dlopen("/usr/lib/atrios/libonnxruntime.so", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) lib = dlopen("libonnxruntime.so", RTLD_LAZY | RTLD_LOCAL);
    if (!lib) {
        fprintf(stderr, "[atri-speaker-host] dlopen libonnxruntime.so failed: %s\n", dlerror());
        return 1;
    }
    const OrtApiBase *(*get_api_base)(void) = dlsym(lib, "OrtGetApiBase");
    if (!get_api_base) return 1;
    g_ort = get_api_base()->GetApi(14);
    if (!g_ort) return 1;

    OrtEnv *env = NULL;
    OrtSessionOptions *opts = NULL;
    OrtMemoryInfo *mem = NULL;
    OrtSession *sess = NULL;

    if (ort_check(g_ort->CreateEnv(ORT_LOGGING_LEVEL_ERROR, "atri_speaker", &env), "CreateEnv")) return 1;
    if (ort_check(g_ort->CreateSessionOptions(&opts), "CreateSessionOptions")) return 1;
    if (ort_check(g_ort->SetIntraOpNumThreads(opts, 2), "IntraOp")) return 1;
    if (ort_check(g_ort->SetInterOpNumThreads(opts, 1), "InterOp")) return 1;
    if (ort_check(g_ort->SetSessionGraphOptimizationLevel(opts, ORT_ENABLE_ALL), "GraphOpt")) return 1;
    if (ort_check(g_ort->CreateCpuMemoryInfo(OrtArenaAllocator, OrtMemTypeDefault, &mem), "CpuMem")) return 1;
    if (ort_check(g_ort->CreateSession(env, model_path, opts, &sess), "Load CAM++")) return 1;

    FbankCtx fctx;
    fbank_init(&fctx);
    float emb[1024];

    if (bench_mode) {
        FILE *fp = fopen(bench_pcm, "rb");
        if (!fp) {
            fprintf(stderr, "[atri-speaker-host] cannot open %s\n", bench_pcm);
            return 1;
        }
        fseek(fp, 0, SEEK_END);
        long sz = ftell(fp);
        fseek(fp, 0, SEEK_SET);
        if (sz > SPK_MAX_BYTES) sz = SPK_MAX_BYTES;
        int16_t *pcm = (int16_t *)malloc((size_t)sz);
        size_t got = fread(pcm, 1, (size_t)sz, fp);
        fclose(fp);

        struct timespec t0, t1;
        clock_gettime(CLOCK_MONOTONIC, &t0);
        int dim = run_embed(sess, mem, &fctx, pcm, (int)(got / 2), emb, 1024);
        clock_gettime(CLOCK_MONOTONIC, &t1);
        double ms = (t1.tv_sec - t0.tv_sec) * 1000.0 + (t1.tv_nsec - t0.tv_nsec) / 1e6;
        printf("BENCH dim=%d samples=%zu ms=%.1f e0=%.4f e1=%.4f\n",
               dim, got / 2, ms, dim > 0 ? emb[0] : 0.0f, dim > 1 ? emb[1] : 0.0f);
        free(pcm);
        return dim > 0 ? 0 : 1;
    }

    fputs("READY\n", stdout);
    fflush(stdout);

    uint8_t *pcm_buf = (uint8_t *)malloc(SPK_MAX_BYTES);
    if (!pcm_buf) return 1;

    while (1) {
        uint32_t n_bytes = 0;
        ssize_t hr = read_full(STDIN_FILENO, &n_bytes, sizeof(n_bytes));
        if (hr != sizeof(n_bytes)) break;
        if (n_bytes == 0 || n_bytes > SPK_MAX_BYTES || (n_bytes & 1)) {
            uint32_t zero = 0;
            if (write_full(STDOUT_FILENO, &zero, sizeof(zero)) < 0) break;
            continue;
        }
        if (read_full(STDIN_FILENO, pcm_buf, n_bytes) != (ssize_t)n_bytes) break;

        int dim = run_embed(sess, mem, &fctx, (const int16_t *)pcm_buf, (int)(n_bytes / 2), emb, 1024);
        uint32_t udim = (dim > 0) ? (uint32_t)dim : 0;
        if (write_full(STDOUT_FILENO, &udim, sizeof(udim)) < 0) break;
        if (udim > 0 && write_full(STDOUT_FILENO, emb, (size_t)udim * sizeof(float)) < 0) break;
    }

    free(pcm_buf);
    g_ort->ReleaseSession(sess);
    g_ort->ReleaseMemoryInfo(mem);
    g_ort->ReleaseSessionOptions(opts);
    g_ort->ReleaseEnv(env);
    return 0;
}
