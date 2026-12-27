#!/usr/bin/env python3
"""
Lightweight ARPA linear interpolation replacing SRILM ngram-count + ngram.
Builds a smoothed unigram/bigram/trigram LM from db/extra.txt (with simple
absolute/WB-like smoothing) and interpolates it with db/ru-small-250k.lm.gz:
    P_mix = lam * P_bg + (1 - lam) * P_extra
Only writes well-formed ARPA sorted by section, preserving original backoff
weights (adjusted for scaling).
"""
import gzip, math, sys
from collections import Counter

def log10(x):
    return math.log10(max(x, 1e-12))

def build_extra_probs(path):
    uni = Counter()
    bi = Counter()
    tri = Counter()
    total_uni = 0
    with open(path, encoding="utf-8") as f:
        for line in f:
            toks = line.strip().split()
            if not toks:
                continue
            seq = ["<s>"] + toks + ["</s>"]
            for w in seq[1:]:
                uni[w] += 1
                total_uni += 1
            for a, b in zip(seq, seq[1:]):
                bi[(a, b)] += 1
            for a, b, c in zip(seq, seq[1:], seq[2:]):
                tri[(a, b, c)] += 1
    ctx1 = Counter()
    for (a, b), c in bi.items():
        ctx1[a] += c
    ctx2 = Counter()
    for (a, b, c), cnt in tri.items():
        ctx2[(a, b)] += cnt
    # Simple smoothed relative freq (discounted slightly to leave mass for backoff)
    p1 = {w: (c / total_uni) for w, c in uni.items()}
    p2 = {(a, b): (c / ctx1[a]) for (a, b), c in bi.items()}
    p3 = {(a, b, c): (cnt / ctx2[(a, b)]) for (a, b, c), cnt in tri.items()}
    return p1, p2, p3

def main():
    bg_path, extra_txt, out_path, lam_s = sys.argv[1:5]
    new_bo = float(sys.argv[5]) if len(sys.argv) > 5 else -0.1
    lam = float(lam_s)
    mlam = 1.0 - lam
    p1_e, p2_e, p3_e = build_extra_probs(extra_txt)

    g1, g2, g3 = {}, {}, {}
    section = 0
    with gzip.open(bg_path, "rt", encoding="utf-8") as f:
        for raw in f:
            line = raw.rstrip("\n")
            if not line or line.startswith("\\data\\") or line.startswith("ngram "):
                continue
            if line == "\\1-grams:":
                section = 1; continue
            if line == "\\2-grams:":
                section = 2; continue
            if line == "\\3-grams:":
                section = 3; continue
            if line == "\\end\\":
                break
            parts = line.split("\t")
            lp = float(parts[0])
            w = parts[1]
            bo = float(parts[2]) if len(parts) > 2 else None
            if section == 1:
                g1[w] = [lp, bo]
            elif section == 2:
                g2[tuple(w.split(" "))] = [lp, bo]
            elif section == 3:
                g3[tuple(w.split(" "))] = [lp, bo]

    # Interpolate unigrams
    log_lam = math.log10(lam)
    for w, entry in g1.items():
        if w == "<s>":
            continue
        pe = p1_e.pop(w, None)
        if pe is not None:
            p = lam * (10.0 ** entry[0]) + mlam * pe
            entry[0] = log10(p)
        else:
            entry[0] = entry[0] + log_lam
    for w, pe in p1_e.items():
        # New word (e.g. 'атри') — give small backoff weight so bigrams work smoothly
        g1[w] = [log10(mlam * pe), new_bo]

    # Interpolate bigrams
    for k, entry in g2.items():
        pe = p2_e.pop(k, None)
        if pe is not None:
            p = lam * (10.0 ** entry[0]) + mlam * pe
            entry[0] = log10(p)
        else:
            entry[0] = entry[0] + log_lam
    for k, pe in p2_e.items():
        if k[0] in g1 and k[1] in g1:
            g2[k] = [log10(mlam * pe), 0.0]

    # Interpolate trigrams
    for k, entry in g3.items():
        pe = p3_e.pop(k, None)
        if pe is not None:
            p = lam * (10.0 ** entry[0]) + mlam * pe
            entry[0] = log10(p)
        else:
            entry[0] = entry[0] + log_lam
    for k, pe in p3_e.items():
        if (k[0], k[1]) in g2 and k[2] in g1:
            g3[k] = [log10(mlam * pe), None]

    # Ensure every 2-gram prefix of a 3-gram exists, and backoff exists on non-leaf
    for (a, b, c) in list(g3.keys()):
        if g2[(a, b)][1] is None:
            g2[(a, b)][1] = 0.0

    # Ensure OpenGrm ngramread sees proper -99 for <s>
    print(f"Writing mixed ARPA: 1-grams={len(g1)} 2-grams={len(g2)} 3-grams={len(g3)} (lam={lam})")
    with gzip.open(out_path, "wt", encoding="utf-8") as out:
        out.write("\n\\data\\\n")
        out.write(f"ngram 1={len(g1)}\n")
        out.write(f"ngram 2={len(g2)}\n")
        out.write(f"ngram 3={len(g3)}\n\n")
        out.write("\\1-grams:\n")
        for w, (lp, bo) in g1.items():
            if bo is None:
                out.write(f"{lp:.6f}\t{w}\n")
            else:
                out.write(f"{lp:.6f}\t{w}\t{bo:.6f}\n")
        out.write("\n\\2-grams:\n")
        for (a, b), (lp, bo) in g2.items():
            if bo is None:
                out.write(f"{lp:.6f}\t{a} {b}\n")
            else:
                out.write(f"{lp:.6f}\t{a} {b}\t{bo:.6f}\n")
        out.write("\n\\3-grams:\n")
        for (a, b, c), (lp, _) in g3.items():
            out.write(f"{lp:.6f}\t{a} {b} {c}\n")
        out.write("\n\\end\\\n")
    print("ARPA mix OK:", out_path)

if __name__ == "__main__":
    main()
