# Custom Vosk dictionary (`атри`)

Adds `атри` directly to `vosk-model-small-ru-0.22` decoding graph (`HCLr.fst`, `Gr.fst`) without SRILM/Phonetisaurus.

## Active V3 build
- `extra.dic`: `атри a1 t rj i0`, `атри a0 t rj i1`
- `mix_arpa.py`: `lambda=0.9982` (default new-word backoff `-0.10`)
- `HCLr.fst` SHA256: `be1b91f158bcdf966a8691c69738afd1957b2cfc0a42eeeb9277ae6c108aedbf`
- `Gr.fst` SHA256: `4ada419ed3ebff021b66c89f9753dec4f2e222e9194a3312e34786956b0bf0e1`
- `disambig_tid.int` is byte-for-byte identical to stock `vosk-model-small-ru-0.22`.

## Rebuild steps
1. Unpack `vosk-model-small-ru-0.22-compile.zip`.
2. Copy `extra.dic`, `extra.txt`, and `mix_arpa.py` into its root (`extra.*` into `db/`).
3. Update `dict.py` to import `phonetisaurus` only when `new_words` is non-empty.
4. Run `python3 mix_arpa.py db/ru-small-250k.lm.gz db/extra.txt data/ru-mix.lm.gz 0.9982`.
5. With OpenFST 1.7.2 + OpenGRM `ngram-1.3.7` + Kaldi graph tools (`tree-info`, `am-info`, `make-h-transducer`, `add-self-loops`, `fstdeterminizestar`, `fstcomposecontext`, `fstaddselfloops`), run `utils/prepare_lang.sh` and `utils/mkgraph_lookahead.sh --self-loop-scale 1.0`.
6. Deploy `HCLr.fst` and `Gr.fst` to `/usr/share/atrios/models/vosk-model-small-ru/graph/` and restart `atri-listener`.
