#!/usr/bin/env bash
# Usage: packaging/notarize.sh path/to/App.app | path/to/file.dmg
# Notarizes a Developer ID build (keychain profile pallago-notary), staples it, and requires Gatekeeper to accept it.
# An .app is zipped for upload (App.zip beside it, re-zipped after stapling); a .dmg must already be signed.
set -euo pipefail
FILE="${1:-}"
[ -e "$FILE" ] || { echo "notarize: no such file: ${FILE:-<missing argument>}" >&2; exit 1; }
FILE="${FILE%/}"
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
case "$FILE" in
  *.app) UPLOAD="${FILE%.app}.zip"; ditto -c -k --keepParent "$FILE" "$UPLOAD" ;;
  *.dmg) UPLOAD="$FILE" ;;
  *) echo "notarize: expected an .app or a .dmg: $FILE" >&2; exit 1 ;;
esac

out="$(xcrun notarytool submit "$UPLOAD" --keychain-profile pallago-notary --wait 2>&1)" || true
echo "$out"
if ! grep -q 'status: Accepted' <<<"$out"; then
  id="$(awk '/^ *id:/{print $2; exit}' <<<"$out")"
  [ -n "$id" ] && xcrun notarytool log "$id" --keychain-profile pallago-notary
  echo "notarize: not accepted" >&2
  exit 1
fi
xcrun stapler staple "$FILE"
if [[ "$FILE" == *.app ]]; then
  ditto -c -k --keepParent "$FILE" "$UPLOAD"   # the zip now carries the stapled ticket
  out="$(spctl -a -t exec -vv "$FILE" 2>&1)"
else
  out="$(spctl -a -t open --context context:primary-signature -vv "$FILE" 2>&1)"
fi
echo "$out"
grep -q 'source=Notarized Developer ID' <<<"$out"
