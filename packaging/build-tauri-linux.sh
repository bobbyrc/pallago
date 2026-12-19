#!/usr/bin/env bash
# Builds build/installers/pallago_<version>_amd64.deb and .AppImage, plus SHA256SUMS-linux.txt.
#
# On the host it builds the packaging/linux container (Ubuntu 22.04, so glibc 2.35 is the floor) and
# runs itself inside it. Podman by default; PALLAGO_CONTAINER_ENGINE=docker for Docker. The container
# keeps its build state in named volumes (pallago-linux-*), never in the checkout's build/, helper/.dev,
# desktop/target or node_modules, so a macOS or host Linux build there is left alone.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
GLIBC_FLOOR=2.35   # Ubuntu 22.04's; the check at the end fails the build if anything needs newer

if [ "${PALLAGO_IN_CONTAINER:-}" != 1 ]; then
  engine="${PALLAGO_CONTAINER_ENGINE:-podman}"
  rust="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' desktop/rust-toolchain.toml)"
  [ -n "$rust" ] || { echo "build-tauri-linux: no channel in desktop/rust-toolchain.toml" >&2; exit 1; }
  image="pallago-linux-build:rust-$rust"
  "$engine" build --platform linux/amd64 --build-arg "RUST_VERSION=$rust" -t "$image" -f packaging/linux/Containerfile packaging/linux
  mkdir -p build/installers
  # In a git worktree, .git is a file naming the main repository's git folder: mount that at the same path.
  git_common="$(cd "$(git rev-parse --git-common-dir)" && pwd)"
  mounts=()
  case "$git_common" in "$ROOT"/*) ;; *) mounts=(-v "$git_common:$git_common") ;; esac
  # Docker writes as root, so the container hands the installers back to this user. Rootless Podman
  # already maps container root to this user, and a chown there would map to a sub-UID instead.
  [ "$(basename "$engine")" = podman ] || mounts+=(-e "HOST_UID=$(id -u)" -e "HOST_GID=$(id -g)")
  "$engine" run --rm --platform linux/amd64 \
    -v "$ROOT:/src" ${mounts[@]+"${mounts[@]}"} \
    -v "$ROOT/build/installers:/out" \
    -v pallago-linux-build:/src/build \
    -v pallago-linux-dev:/src/helper/.dev \
    -v pallago-linux-target:/src/desktop/target \
    -v pallago-linux-node:/src/desktop/ui/node_modules \
    -v pallago-linux-cargo:/usr/local/cargo/registry \
    -e PALLAGO_IN_CONTAINER=1 \
    -w /src "$image" packaging/build-tauri-linux.sh
  ls -l build/installers
  exit 0
fi

# ---------- Inside the container ----------
[ -d /out ] || { echo "build-tauri-linux: /out is not mounted; run this script on the host" >&2; exit 1; }
git config --global --add safe.directory '*'   # the checkout's owner differs from the container user under Docker

# Same staleness rule as build-tauri-macos.sh: build-runtime.sh always rebuilds, so call it only when an input is newer.
C=build/runtime/.complete
rebuild=0
[ -f "$C" ] || rebuild=1
for f in helper/pins.env helper/setup-dev.sh helper/*.py helper/hooks/*.py bridge/ra_bizhawk_bridge.py bridge/ra_mmbn3_shim.py games/*.json packaging/build-runtime.sh packaging/build_runtime.py packaging/fuse.py packaging/soeclient.patch; do
  case "${f##*/}" in test_*) continue ;; esac
  [ "$f" -nt "$C" ] && rebuild=1
done
[ "$rebuild" = 1 ] && packaging/build-runtime.sh
[ -f "$C" ] || { echo "build-tauri-linux: $C is missing after build-runtime.sh" >&2; exit 1; }

# node_modules is a volume: npm ci can't remove its mount point, so install only when the lockfile changed.
lock_sum="$(sha256sum desktop/ui/package-lock.json | cut -d' ' -f1)"
if [ "$(cat desktop/ui/node_modules/.pallago-lock 2>/dev/null)" != "$lock_sum" ]; then
  find desktop/ui/node_modules -mindepth 1 -maxdepth 1 -exec rm -rf {} +
  (cd desktop/ui && npm ci)
  echo "$lock_sum" > desktop/ui/node_modules/.pallago-lock
fi

(cd desktop && ui/node_modules/.bin/tauri build --bundles deb,appimage --config src-tauri/tauri.bundle.conf.json)

bundle=desktop/target/release/bundle
debs=("$bundle"/deb/*.deb)
appimages=("$bundle"/appimage/*.AppImage)
[ "${#debs[@]}" = 1 ] && [ -f "${debs[0]}" ] || { echo "build-tauri-linux: expected one .deb in $bundle/deb" >&2; exit 1; }
[ "${#appimages[@]}" = 1 ] && [ -f "${appimages[0]}" ] || { echo "build-tauri-linux: expected one .AppImage in $bundle/appimage" >&2; exit 1; }

# The glibc floor: the newest GLIBC_x.y symbol version any ELF file in the package asks for.
check="$(mktemp -d)"
dpkg-deb -x "${debs[0]}" "$check"
newest="$(find "$check" -type f -print0 | xargs -0 file -N --mime-type | sed -n 's/: *application\/x-\(sharedlib\|executable\|pie-executable\)$//p' \
  | while read -r elf; do objdump -T "$elf" 2>/dev/null; done | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)"
rm -rf "$check"
echo "build-tauri-linux: the newest glibc any packaged file needs is $newest (floor $GLIBC_FLOOR)"
[ "$(printf '%s\n%s\n' "$newest" "$GLIBC_FLOOR" | sort -V | tail -1)" = "$GLIBC_FLOOR" ] \
  || { echo "build-tauri-linux: $newest is newer than the $GLIBC_FLOOR floor" >&2; exit 1; }

rm -f /out/*.deb /out/*.AppImage /out/SHA256SUMS-linux.txt
cp "${debs[0]}" "${appimages[0]}" /out/
(cd /out && sha256sum ./*.deb ./*.AppImage > SHA256SUMS-linux.txt)
[ -z "${HOST_UID:-}" ] || chown "$HOST_UID:${HOST_GID:-$HOST_UID}" /out/*   # set under Docker only; see the host part
cat /out/SHA256SUMS-linux.txt
