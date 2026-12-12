#!/usr/bin/env bash
# Builds and signs build/Pallago.app. PALLAGO_SIGN_IDENTITY unset = ad-hoc; set = Developer ID with hardened runtime.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
VERSION=0.1.0
APP="$ROOT/build/Pallago.app"

C=build/runtime/.complete
rebuild=0
[ -f "$C" ] || rebuild=1
for f in helper/pins.env helper/setup-dev.sh helper/*.py bridge/ra_bizhawk_bridge.py packaging/build-runtime.sh packaging/build_runtime.py packaging/fuse.py; do
  case "${f##*/}" in test_*) continue ;; esac   # the same helper files build-runtime.sh copies
  [ "$f" -nt "$C" ] && rebuild=1
done
[ "$rebuild" = 1 ] && packaging/build-runtime.sh
ARCHS=(--arch arm64 --arch x86_64)
(cd app && swift build -c release "${ARCHS[@]}")
BIN="$(cd app && swift build -c release "${ARCHS[@]}" --show-bin-path 2>/dev/null)/Pallago"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/Pallago"
sed -e "s/__VERSION__/$VERSION/" -e "s/__BUILD__/$(git rev-list --count HEAD)/" packaging/Info.plist > "$APP/Contents/Info.plist"
ditto build/runtime "$APP/Contents/Resources"
rm -f "$APP/Contents/Resources/.complete"

packaging/sign-macos.sh "$APP"
