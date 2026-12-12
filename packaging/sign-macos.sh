#!/usr/bin/env bash
# Usage: packaging/sign-macos.sh path/to/App.app
# Signs every Mach-O under Contents/Resources one by one, then the app, then verifies. Never --deep.
# PALLAGO_SIGN_IDENTITY unset = ad-hoc; set = that identity with hardened runtime and a timestamp.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="${1:-}"
[ -d "$APP" ] || { echo "sign-macos: no such app: ${APP:-<missing argument>}" >&2; exit 1; }

sign=(codesign --force --sign "${PALLAGO_SIGN_IDENTITY:--}")
[ -n "${PALLAGO_SIGN_IDENTITY:-}" ] && sign+=(--options runtime --timestamp)
PY="$APP/Contents/Resources/python/bin/python3.13"
ENT="$ROOT/packaging/python.entitlements"
macho() { [[ "$(file -b "$1")" == Mach-O* ]]; }
while IFS= read -r -d '' f; do
  macho "$f" || continue
  if [ "$f" = "$PY" ] && [ -f "$ENT" ]; then
    "${sign[@]}" --entitlements "$ENT" "$f"
  else
    "${sign[@]}" "$f"
  fi
done < <(find "$APP/Contents/Resources" -type f -print0)
"${sign[@]}" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
