#!/bin/bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
STAGE_DIR=""
NATIVE_BUILD=0
STATION_SPOTTER=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --stage-dir) STAGE_DIR="$2"; shift 2 ;;
    --native) NATIVE_BUILD=1; shift ;;
    --station-spotter) STATION_SPOTTER=1; shift ;;
    -h|--help)
      echo "Usage: $0 --stage-dir <dir> [--native] [--station-spotter]"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

[ -n "$STAGE_DIR" ] || { echo "Error: --stage-dir <dir> is required" >&2; exit 2; }
export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "Error: Cargo is required for the Atri Rust workspace" >&2; exit 1; }

MANIFEST="$PROJECT_ROOT/board/yandex/station2/src/atri/Cargo.toml"
TARGET=aarch64-unknown-linux-gnu
TARGET_ARGS=()
CC_BIN="gcc"
if [ "$NATIVE_BUILD" -eq 0 ]; then
  CC_BIN="${CROSS_COMPILE:-aarch64-linux-gnu-}gcc"
  [ -x "$(command -v "$CC_BIN" 2>/dev/null || true)" ] || { echo "Error: cross linker not found: $CC_BIN" >&2; exit 1; }
  export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$CC_BIN"
  TARGET_ARGS+=(--target "$TARGET")
fi

cargo build --manifest-path "$MANIFEST" --workspace --release "${TARGET_ARGS[@]}"

if [ "$NATIVE_BUILD" -eq 1 ]; then
  BIN_DIR="$PROJECT_ROOT/board/yandex/station2/src/atri/target/release"
else
  BIN_DIR="$PROJECT_ROOT/board/yandex/station2/src/atri/target/$TARGET/release"
fi

install -d "$STAGE_DIR/usr/lib/atrios/atri/plugins"   "$STAGE_DIR/usr/share/atrios/atri/plugins.d"   "$STAGE_DIR/usr/share/atrios/models/oww"   "$STAGE_DIR/usr/share/licenses/atrios/atri-bus"   "$STAGE_DIR/usr/share/doc/atrios/atri" "$STAGE_DIR/etc/init.d"

install -m 755 "$BIN_DIR/atri-bus" "$STAGE_DIR/usr/lib/atrios/atri-bus"
install -m 755 "$BIN_DIR/atri-plugin-manager" "$STAGE_DIR/usr/lib/atrios/atri-plugin-manager"
for plug in atri-listener atri-router atri-persona atri-tts; do
  install -m 755 "$BIN_DIR/$plug" "$STAGE_DIR/usr/lib/atrios/atri/plugins/$plug"
  install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/plugins/$plug/manifest.json"     "$STAGE_DIR/usr/share/atrios/atri/plugins.d/$plug.json"
done

# Build native openWakeWord ONNX host (atri-oww-host) and stage models
if [ -f "$PROJECT_ROOT/board/yandex/station2/src/atri_oww_host.c" ]; then
  "$CC_BIN" -O2 -Wall -o "$STAGE_DIR/usr/lib/atrios/atri-oww-host"     "$PROJECT_ROOT/board/yandex/station2/src/atri_oww_host.c" -ldl -lm
  chmod 755 "$STAGE_DIR/usr/lib/atrios/atri-oww-host"
fi
# Build native CAM++ ONNX speaker-embedding host (atri-speaker-host)
if [ -f "$PROJECT_ROOT/board/yandex/station2/src/atri_speaker_host.c" ]; then
  "$CC_BIN" -O2 -Wall -o "$STAGE_DIR/usr/lib/atrios/atri-speaker-host"     "$PROJECT_ROOT/board/yandex/station2/src/atri_speaker_host.c" -ldl -lm
  chmod 755 "$STAGE_DIR/usr/lib/atrios/atri-speaker-host"
fi
if [ -d "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/share/atrios/models/speaker" ]; then
  mkdir -p "$STAGE_DIR/usr/share/atrios/models/speaker"
  cp -a "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/share/atrios/models/speaker/."     "$STAGE_DIR/usr/share/atrios/models/speaker/"
fi
if [ -d "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/share/atrios/models/oww" ]; then
  cp -a "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/usr/share/atrios/models/oww/."     "$STAGE_DIR/usr/share/atrios/models/oww/"
fi

install -m 755 "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/etc/init.d/S58atri-bus"   "$STAGE_DIR/etc/init.d/S58atri-bus"
install -m 755 "$PROJECT_ROOT/board/yandex/station2/rootfs_overlay/etc/init.d/S59atri-plugin-manager"   "$STAGE_DIR/etc/init.d/S59atri-plugin-manager"
install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/plugins.d.README"   "$STAGE_DIR/usr/share/atrios/atri/plugins.d/README"
install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/messagebus/LICENSE"   "$STAGE_DIR/usr/share/licenses/atrios/atri-bus/LICENSE"
install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/README.md"   "$STAGE_DIR/usr/share/doc/atrios/atri/README.md"
install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/PLUGIN_MANIFEST.md"   "$STAGE_DIR/usr/share/doc/atrios/atri/PLUGIN_MANIFEST.md"
install -m 644 "$PROJECT_ROOT/board/yandex/station2/src/atri/messagebus/UPSTREAM.md"   "$STAGE_DIR/usr/share/doc/atrios/atri/UPSTREAM.md"

if [ "$STATION_SPOTTER" -eq 1 ]; then
  bash "$PROJECT_ROOT/scripts/stage_station_command_spotter.sh" --stage-dir "$STAGE_DIR"
fi
chmod 755 "$STAGE_DIR/usr/lib/atrios/atri-bus" "$STAGE_DIR/usr/lib/atrios/atri-plugin-manager"
echo "[atri] staged unified Atri Bus, module manager, 4 modules, and openWakeWord host"
