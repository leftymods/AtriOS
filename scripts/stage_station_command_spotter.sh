#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STAGE_DIR=""
HOST_BINARY=""
VQE_HOST_BINARY=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage-dir) STAGE_DIR="$2"; shift 2 ;;
    --host-binary) HOST_BINARY="$2"; shift 2 ;;
    --vqe-host-binary) VQE_HOST_BINARY="$2"; shift 2 ;;
    -h|--help)
      echo "Usage: $0 --stage-dir <dir> [--host-binary <built-binary>]"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
[ -n "$STAGE_DIR" ] || { echo "Error: --stage-dir is required" >&2; exit 2; }

TMP_BINARY=""
if [ -z "$HOST_BINARY" ]; then
  TMP_BINARY="$(mktemp)"
  HOST_BINARY="$TMP_BINARY"
  trap 'rm -f -- "$TMP_BINARY"' EXIT
  bash "$PROJECT_ROOT/scripts/build_station_command_spotter.sh" --output "$HOST_BINARY"
fi
[ -s "$HOST_BINARY" ] || { echo "Error: station spotter host binary missing: $HOST_BINARY" >&2; exit 1; }

SOURCE_RUNTIME="$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/lib/atrios/android-runtime"
SOURCE_MODEL="$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/share/atrios/models/spotter/command"
SOURCE_WAKE_MODELS="$PROJECT_ROOT/board/yandex/station2/spotter_models/activation"
DEST_RUNTIME="$STAGE_DIR/usr/lib/atrios/android-runtime"
DEST_MODEL="$STAGE_DIR/usr/share/atrios/models/spotter/command"
DEST_WAKE_MODELS="$STAGE_DIR/usr/share/atrios/models/spotter/activation"
install -d "$DEST_RUNTIME" "$DEST_MODEL"
for file in linker64 libc.so libm.so libdl.so liblog.so libc++.so ld-android.so libyandex_spotter.so libyandex_vqe.so; do
  [ -s "$SOURCE_RUNTIME/$file" ] || { echo "Error: missing station runtime asset: $SOURCE_RUNTIME/$file" >&2; exit 1; }
  install -m 755 "$SOURCE_RUNTIME/$file" "$DEST_RUNTIME/$file"
done
for file in acoustic_model.nnet flags.txt words.txt; do
  [ -s "$SOURCE_MODEL/$file" ] || { echo "Error: missing command model asset: $SOURCE_MODEL/$file" >&2; exit 1; }
  install -m 644 "$SOURCE_MODEL/$file" "$DEST_MODEL/$file"
done
for model in alisa atri; do
  [ -s "$SOURCE_WAKE_MODELS/$model/acoustic_model.nnet" ] || { echo "Error: missing OEM wake model: $SOURCE_WAKE_MODELS/$model" >&2; exit 1; }
  install -d "$DEST_WAKE_MODELS/$model"
  cp -a "$SOURCE_WAKE_MODELS/$model/." "$DEST_WAKE_MODELS/$model/"
done
install -m 755 "$HOST_BINARY" "$STAGE_DIR/usr/lib/atrios/atri-spotter-host"
if [ -z "$VQE_HOST_BINARY" ]; then
  TMP_VQE_BINARY="$(mktemp)"
  VQE_HOST_BINARY="$TMP_VQE_BINARY"
  bash "$PROJECT_ROOT/scripts/build_station_vqe.sh" --output "$VQE_HOST_BINARY"
  install -m 755 "$VQE_HOST_BINARY" "$STAGE_DIR/usr/lib/atrios/atri-vqe-host"
  rm -f -- "$TMP_VQE_BINARY"
else
  [ -s "$VQE_HOST_BINARY" ] || { echo "Error: station VQE host binary missing: $VQE_HOST_BINARY" >&2; exit 1; }
  install -m 755 "$VQE_HOST_BINARY" "$STAGE_DIR/usr/lib/atrios/atri-vqe-host"
fi
echo "[station-spotter] staged OEM command and supported activation models, isolated Bionic runtime and Rust host"
