#!/usr/bin/env bash
# Builds build/runtime/{python,Archipelago,helper,bridge}: exactly what goes into Contents/Resources.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
source helper/pins.env
"$ROOT/helper/setup-dev.sh"

DEV="$ROOT/helper/.dev"
B="$ROOT/build"
RT="$B/runtime"
rm -rf "$B/stage-arm64" "$B/stage-x86_64" "$RT"   # fuse can leave a partial output dir behind
mkdir -p "$B/py" "$RT/Archipelago" "$RT/helper" "$RT/bridge"

mkdir -p "$B"
# Cython only builds _speedups (below). Its arm64 and x86_64 wheels differ in file names, so it cannot be fused.
grep -vi '^cython[^A-Za-z0-9_.-]' "$DEV/requirements.txt" > "$B/requirements-runtime.txt"

for arch in aarch64 x86_64; do
  short=$([ "$arch" = aarch64 ] && echo arm64 || echo x86_64)
  stage="$B/stage-$short/python"
  UV_PYTHON_INSTALL_DIR="$B/py" uv python install "cpython-$PYTHON_VERSION-macos-$arch-none"
  mkdir -p "$B/stage-$short"
  cp -R "$B/py/cpython-$PYTHON_VERSION-macos-$arch-none" "$stage"
  (cd "$stage" && rm -rf include share lib/python3.13/{test,idlelib,tkinter,turtledemo,ensurepip} \
    lib/python3.13/lib-dynload/_tkinter* lib/tcl9* lib/tk9* lib/itcl* lib/thread* lib/libtcl*)
  sp="$stage/lib/python3.13/site-packages"
  uv pip install --quiet --python-version 3.13 --python-platform "$arch-apple-darwin" --only-binary :all: \
    --target "$sp" -r "$B/requirements-runtime.txt" 'setuptools<81'
  rm -rf "$sp/bin"   # console scripts carry arch-specific shebangs and are not needed
  find "$stage" -name __pycache__ -type d -prune -exec rm -rf {} +   # compileall rebuilds them after fusing
done

python3 "$ROOT/packaging/fuse.py" "$B/stage-arm64/python" "$B/stage-x86_64/python" "$RT/python"
rm -rf "$B/stage-arm64" "$B/stage-x86_64"   # only fuse reads them

git -C "$DEV/Archipelago" archive "$AP_COMMIT" | tar -x -C "$RT/Archipelago"
cp -R "$DEV/Archipelago/worlds/tracker" "$RT/Archipelago/worlds/tracker"

tmp="$(mktemp -d)"
cp "$DEV/Archipelago/_speedups.pyx" "$DEV/Archipelago/intset.h" "$tmp/"
[ ! -f "$DEV/Archipelago/_speedups.pyxbld" ] || cp "$DEV/Archipelago/_speedups.pyxbld" "$tmp/"
(cd "$tmp" && SKIP_REQUIREMENTS_UPDATE=1 ARCHFLAGS="-arch arm64 -arch x86_64" "$DEV/venv/bin/cythonize" -b -i _speedups.pyx)
cp "$tmp"/_speedups*.so "$RT/Archipelago/"
rm -rf "$tmp" "$RT/Archipelago/_speedups.pyx" "$RT/Archipelago/_speedups.pyxbld"
archs="$(lipo -archs "$RT"/Archipelago/_speedups*.so)"
echo "_speedups slices: $archs"
case "$archs" in *arm64*x86_64*|*x86_64*arm64*) ;; *) echo "_speedups is not universal2" >&2; exit 1;; esac

for f in helper/*.py; do   # every helper script; tests stay out of the bundle
  case "${f##*/}" in test_*) ;; *) cp "$f" "$RT/helper/" ;; esac
done
cp bridge/ra_bizhawk_bridge.py "$RT/bridge/"   # beside helper/, so HelperConfig.running("../bridge/...") finds it

"$RT/python/bin/python3.13" -m compileall -q -j0 --invalidation-mode unchecked-hash "$RT/python" "$RT/Archipelago" "$RT/helper" "$RT/bridge"

du -sh "$RT/python" "$RT/Archipelago" "$RT/helper" "$RT/bridge"
touch "$RT/.complete"   # last step: build-app.sh treats a runtime without it as partial
