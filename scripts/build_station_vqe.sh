#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUTPUT=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) OUTPUT="$2"; shift 2 ;;
    -h|--help)
      echo "Usage: $0 --output <atri-vqe-host-path>"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
[ -n "$OUTPUT" ] || { echo "Error: --output is required" >&2; exit 2; }

RUSTC="${RUSTC:-$(command -v rustc || true)}"
[ -x "$RUSTC" ] || { echo "Error: rustc is required" >&2; exit 1; }
RUSTUP="${RUSTUP:-$(command -v rustup || true)}"
if [ -n "$RUSTUP" ] && ! "$RUSTUP" target list --installed | grep -qx 'aarch64-linux-android'; then
  "$RUSTUP" target add aarch64-linux-android
fi

SYSROOT="$("$RUSTC" --print sysroot)"
HOST="$("$RUSTC" -vV | sed -n 's/^host: //p')"
LLD="$SYSROOT/lib/rustlib/$HOST/bin/rust-lld"
[ -x "$LLD" ] || { echo "Error: rust-lld missing: $LLD" >&2; exit 1; }
RUNTIME_DIR="$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/lib/atrios/android-runtime"
[ -s "$RUNTIME_DIR/libyandex_vqe.so" ] || { echo "Error: station VQE library missing" >&2; exit 1; }
[ -s "$RUNTIME_DIR/libc.so" ] || { echo "Error: station Android libc missing" >&2; exit 1; }

mkdir -p "$(dirname "$OUTPUT")"
"$RUSTC" \
  --edition=2021 \
  --target aarch64-linux-android \
  --crate-type bin \
  -C opt-level=2 \
  -C panic=abort \
  -C linker="$LLD" \
  -C linker-flavor=ld.lld \
  -L "native=$RUNTIME_DIR" \
  -C link-arg=-nostdlib \
  -C link-arg=-pie \
  -C link-arg=-e \
  -C link-arg=_start \
  -C link-arg=-l:libc.so \
  -C link-arg=-l:libyandex_vqe.so \
  -C link-arg=--dynamic-linker=/usr/lib/atrios/android-runtime/linker64 \
  "$PROJECT_ROOT/board/yandex/station2/src/station-vqe-host/main.rs" \
  -o "$OUTPUT"
chmod 755 "$OUTPUT"
echo "[station-vqe] built $OUTPUT"
