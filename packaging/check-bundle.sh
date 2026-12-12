#!/usr/bin/env bash
# Usage: packaging/check-bundle.sh path/to/Pallago.app
# Copies the app aside and proves the copy runs, is still validly signed afterwards, and is universal.
set -uo pipefail
STEP=init
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="${1:-}"
[ -d "$APP" ] || { echo "check-bundle: no such app: ${APP:-<missing argument>}" >&2; exit 1; }

step() { STEP="$1"; echo "== $1"; }
trap 'rc=$?; [ $rc -ne 0 ] && echo "check-bundle: FAILED at step: $STEP" >&2; [ -n "${PID:-}" ] && kill "$PID" 2>/dev/null; rm -rf "${TMP:-}"; exit $rc' EXIT
set -e

TMP="$(mktemp -d)"
COPY="$TMP/Pallago copy"
step "copy app"
ditto "$APP" "$COPY"
for arch in arm64 x86_64; do
  step "smoke $arch"
  python3 "$ROOT/packaging/smoke.py" --resources "$COPY/Contents/Resources" --arch "$arch"
done
step "signature still valid after smoke runs"
codesign --verify --deep --strict "$COPY"
step "binary is universal"
archs="$(lipo -archs "$COPY/Contents/MacOS/pallago")"
echo "$archs"
[[ "$archs" == *arm64* && "$archs" == *x86_64* ]]
step "launch stays up for 5 s"
mkdir -p "$TMP/home"
HOME="$TMP/home" "$COPY/Contents/MacOS/pallago" >/dev/null 2>&1 &
PID=$!
sleep 5
kill -0 "$PID"
kill "$PID"; wait "$PID" 2>/dev/null || true
PID=
echo "check-bundle: OK"
