#!/usr/bin/env bash
# Android helper. Usage:
#   scripts/android.sh build     # debug arm64 APK
#   scripts/android.sh release   # release arm64 APK (unsigned unless signing is configured)
#   scripts/android.sh install   # adb install the debug APK on a connected device
#   scripts/android.sh dev       # live-reload dev on a connected device/emulator
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=env.sh
source "$ROOT/scripts/env.sh"
cd "$ROOT/apps/client"
APK_DIR="$ROOT/apps/client/src-tauri/gen/android/app/build/outputs/apk"

case "${1:-build}" in
  build)   pnpm tauri android build --debug --apk --target aarch64
           ls -1 "$APK_DIR"/*/debug/*.apk ;;
  release) pnpm tauri android build --apk --target aarch64
           ls -1 "$APK_DIR"/*/release/*.apk ;;
  install) adb install -r "$APK_DIR"/universal/debug/app-universal-debug.apk ;;
  dev)     pnpm tauri android dev ;;
  *) echo "unknown command: $1" >&2; exit 2 ;;
esac
