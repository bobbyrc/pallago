#!/usr/bin/env bash
# Builds build/installers/pallago.dmg: a universal Tauri pallago.app with build/runtime/ as its resources.
# Signed and notarized only when PALLAGO_SIGN_IDENTITY is set; otherwise ad-hoc signed.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
[ "$(uname)" = Darwin ] || { echo "build-tauri-macos: this builds a macOS app; run it on a Mac" >&2; exit 1; }

# build-runtime.sh always rebuilds, so call it only when an input is newer.
C=build/runtime/.complete
rebuild=0
[ -f "$C" ] || rebuild=1
for f in helper/pins.env helper/setup-dev.sh helper/*.py helper/hooks/*.py bridge/ra_bizhawk_bridge.py bridge/ra_mmbn3_shim.py games/*.json packaging/build-runtime.sh packaging/build_runtime.py packaging/fuse.py packaging/soeclient.patch; do
  case "${f##*/}" in test_*) continue ;; esac
  [ "$f" -nt "$C" ] && rebuild=1
done
[ "$rebuild" = 1 ] && packaging/build-runtime.sh
[ -f "$C" ] || { echo "build-tauri-macos: $C is missing after build-runtime.sh" >&2; exit 1; }

(cd desktop && rustup target add aarch64-apple-darwin x86_64-apple-darwin)
[ -d desktop/ui/node_modules ] || (cd desktop/ui && npm ci)

# Tauri must not sign: packaging/sign-macos.sh signs the app, and notarize.sh the dmg.
(cd desktop && env -u APPLE_SIGNING_IDENTITY -u APPLE_CERTIFICATE -u APPLE_ID -u APPLE_PASSWORD \
  -u APPLE_TEAM_ID -u APPLE_API_KEY -u APPLE_API_ISSUER \
  ui/node_modules/.bin/tauri build --target universal-apple-darwin --bundles app \
  --config src-tauri/tauri.bundle.conf.json)

BUILT=desktop/target/universal-apple-darwin/release/bundle/macos/pallago.app
[ -d "$BUILT" ] || { echo "build-tauri-macos: no built app at $BUILT" >&2; exit 1; }
rm -rf build/tauri
mkdir -p build/tauri
ditto "$BUILT" build/tauri/pallago.app
rm -f build/tauri/pallago.app/Contents/Resources/.complete   # a build marker, not app content

packaging/sign-macos.sh build/tauri/pallago.app
packaging/check-bundle.sh build/tauri/pallago.app

mkdir build/tauri/dmg
ditto build/tauri/pallago.app build/tauri/dmg/pallago.app
ln -s /Applications build/tauri/dmg/Applications
mkdir -p build/installers
hdiutil create -volname pallago -srcfolder build/tauri/dmg -ov -format UDZO build/installers/pallago.dmg

if [ -n "${PALLAGO_SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$PALLAGO_SIGN_IDENTITY" --timestamp build/installers/pallago.dmg
  packaging/notarize.sh build/installers/pallago.dmg
else
  echo "build-tauri-macos: PALLAGO_SIGN_IDENTITY unset: the app is ad-hoc signed and the dmg is not notarized"
fi
echo "$ROOT/build/installers/pallago.dmg"
