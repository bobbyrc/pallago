#!/usr/bin/env python3
"""Builds build/runtime/ for the OS it runs on: exactly what an app ships as its resources.

  build/runtime/python/        python-build-standalone CPython (macOS universal2, Linux or Windows x86_64)
  build/runtime/Archipelago/   pinned source + worlds/tracker, _speedups built, bytecode precompiled
  build/runtime/helper/*.py    every non-test helper script
  build/runtime/helper/hooks/*.py  one file per game hook (helper/hooks/)
  build/runtime/bridge/ra_bizhawk_bridge.py
  build/runtime/bridge/ra_mmbn3_shim.py
  build/runtime/bridge/ra_lua_host.py
  build/runtime/games/*.json   one file per ROM game, beside helper/ where play.py reads it
  build/runtime/soeclient/     evermore: ap-soeclient, built from pinned source with packaging/soeclient.patch
  build/runtime/.complete      written last

Run it through packaging/build-runtime.sh or packaging/build-runtime.ps1. Standard library only.
`build_runtime.py --soeclient-only` builds just the client, into helper/.dev/soeclient, for `mise run dev`.
`build_runtime.py --msys2-toolchain` (Windows CI) installs the client's pinned build toolchain into MSYS2.
"""

import hashlib
import io
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "helper"))
import dev  # noqa: E402  (helper/dev.py: pins and the dev venv)

B = ROOT / "build"
# uv build's options for the wheels built from source here: only the hashed build requirements in this file.
PINNED_BUILD = ["--build-constraints", ROOT / "packaging" / "build-constraints.txt", "--require-hashes"]
RT = B / "runtime"
DEV = ROOT / "helper" / ".dev"

# Stripped from every interpreter: tests, IDLE, Tk, headers and the libpython link stub (its arm64 and x86_64
# copies differ, so fuse.py cannot join them) are never used by the helpers.
POSIX_STRIP = ["include", "share", "lib/python3.13/test", "lib/python3.13/idlelib", "lib/python3.13/tkinter",
               "lib/python3.13/turtledemo", "lib/python3.13/ensurepip", "lib/python3.13/lib-dynload/_tkinter*",
               "lib/tcl9*", "lib/tk9*", "lib/itcl*", "lib/thread*", "lib/libtcl*", "lib/libtk*", "lib/libpython*.tbd*"]
WINDOWS_STRIP = ["include", "libs", "tcl", "Lib/test", "Lib/idlelib", "Lib/tkinter", "Lib/turtledemo",
                 "Lib/ensurepip", "DLLs/_tkinter.pyd", "DLLs/tcl*.dll", "DLLs/tk*.dll"]


def targets() -> list[dict]:
    """One entry per interpreter to build; macOS builds two slices that fuse.py joins."""
    if sys.platform == "darwin":
        return [{"key": f"macos-{arch}-none", "platform": f"{arch}-apple-darwin", "stage": f"stage-{short}",
                 "site": "lib/python3.13/site-packages", "strip": POSIX_STRIP}
                for arch, short in (("aarch64", "arm64"), ("x86_64", "x86_64"))]
    if platform.machine().lower() not in ("x86_64", "amd64"):
        sys.exit(f"build_runtime: only x86_64 is supported on {sys.platform}, not {platform.machine()}")
    if sys.platform == "win32":
        return [{"key": "windows-x86_64-none", "platform": "x86_64-pc-windows-msvc", "stage": "stage",
                 "site": "Lib/site-packages", "strip": WINDOWS_STRIP}]
    if sys.platform.startswith("linux"):
        return [{"key": "linux-x86_64-gnu", "platform": "x86_64-unknown-linux-gnu", "stage": "stage",
                 "site": "lib/python3.13/site-packages", "strip": POSIX_STRIP}]
    sys.exit(f"build_runtime: unsupported OS {sys.platform}")


# A requirement pinned to one git commit: `name @ git+URL@<40-hex commit>[#anything]`.
GIT_REQUIREMENT = re.compile(rb"^([A-Za-z0-9_.-]+) *@ *git\+(\S+)@([0-9a-f]{40})(#\S*)? *\r?$")


def wheel_git_requirements(data: bytes, build_wheel) -> bytes:
    """--only-binary refuses git requirements (worlds/zillion's zilliandomizer), so each one becomes a wheel that
    build_wheel(url, commit) builds from that commit. A git requirement not pinned to a full commit is an error."""
    out = []
    for line in data.splitlines(keepends=True):
        if b"git+" in line:
            m = GIT_REQUIREMENT.match(line.rstrip(b"\n"))
            if not m:
                sys.exit(f"build_runtime: git requirement not pinned to a full commit: {line.decode().strip()}")
            wheel = build_wheel(m[2].decode(), m[3].decode())
            line = f"{m[1].decode()} @ {wheel.as_uri()}\n".encode()
        out.append(line)
    return b"".join(out)


def build_git_wheel(url: str, commit: str) -> Path:
    """Builds the package at that commit into build/wheels (pure Python, so one wheel serves every target)."""
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp) / "src"
        run("git", "init", "--quiet", src)
        # --tags: setuptools_scm versions the wheel from the tag on that commit (0.9.1, not 0.1.dev1).
        run("git", "-C", src, "fetch", "--quiet", "--depth", "1", "--tags", url, commit)
        run("git", "-C", src, "checkout", "--quiet", "FETCH_HEAD")
        head = subprocess.run(["git", "-C", str(src), "rev-parse", "HEAD"], check=True,
                              capture_output=True, text=True).stdout.strip()
        if head != commit:
            sys.exit(f"build_runtime: {url} fetched {head}, not {commit}")
        out = Path(tmp) / "dist"
        run("uv", "build", "--wheel", "--quiet", *PINNED_BUILD, "--out-dir", out, src)
        wheels = list(out.glob("*-py3-none-any.whl"))
        if len(wheels) != 1:
            found = [p.name for p in out.iterdir()]
            sys.exit(f"build_runtime: expected one pure-Python wheel from {url}, found {found}")
        (B / "wheels").mkdir(exist_ok=True)
        return Path(shutil.copy(wheels[0], B / "wheels"))


def run(*cmd, **kw) -> None:
    subprocess.run([str(c) for c in cmd], check=True, **kw)


def remove(path: Path) -> None:
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    elif path.exists() or path.is_symlink():
        path.unlink()


def strip(root: Path, patterns: list[str]) -> None:
    for pattern in patterns:
        for path in root.glob(pattern):
            remove(path)


# GitHub serves release assets from github.com, which redirects to one of these (codeload: source archives).
DOWNLOAD_HOSTS = {"github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com",
                  "codeload.github.com"}
MAX_ARCHIVE = 200_000_000  # each archive is 20 to 35 MB
DOWNLOAD_TRIES = 4  # one TLS handshake timeout once failed a whole runtime build


def sha_key(t: dict) -> str:
    return "PYTHON_SHA256_" + t["platform"].upper().replace("-", "_")


PYPI_HOSTS = {"files.pythonhosted.org"}


def check_download_url(url: str, hosts: set[str] = DOWNLOAD_HOSTS) -> None:
    u = urllib.parse.urlsplit(url)
    if u.scheme != "https" or u.hostname not in hosts:
        sys.exit(f"build_runtime: refusing to download from {url}: not one of {sorted(hosts)}")


class OnlyHosts(urllib.request.HTTPRedirectHandler):
    def __init__(self, hosts: set[str]):
        self.hosts = hosts

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        check_download_url(newurl, self.hosts)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url: str, dest: Path, hosts: set[str] = DOWNLOAD_HOSTS, sleep=time.sleep) -> None:
    check_download_url(url, hosts)
    for attempt in range(1, DOWNLOAD_TRIES + 1):
        print(f"Downloading {url}")
        try:
            with urllib.request.build_opener(OnlyHosts(hosts)).open(url, timeout=60) as r, open(dest, "wb") as out:
                size = 0
                while chunk := r.read(1 << 20):
                    size += len(chunk)
                    if size > MAX_ARCHIVE:
                        sys.exit(f"build_runtime: {url} is larger than {MAX_ARCHIVE} bytes")
                    out.write(chunk)
            return
        except urllib.error.HTTPError:
            raise
        except (urllib.error.URLError, TimeoutError, ConnectionError) as e:
            if attempt == DOWNLOAD_TRIES:
                raise
            print(f"build_runtime: {url} failed ({e}); trying again in {2 * attempt} s")
            sleep(2 * attempt)


def sha256(path: Path) -> str:
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def safe_member(member: tarfile.TarInfo, dest: str) -> tarfile.TarInfo:
    """The data filter refuses names and links that leave dest, but strips a leading slash; refuse that too."""
    if member.name.startswith(("/", "\\")) or os.path.isabs(member.name):
        raise tarfile.AbsolutePathError(member)
    return tarfile.data_filter(member, dest)


def fetch_pinned(url: str, name: str, want: str, what: str, downloads: Path, fetch=download) -> Path:
    """downloads/name, fetched from url unless a copy with the pinned SHA-256 is already there. A mismatch stops the
    build before anything is unpacked."""
    archive = downloads / name
    if not (archive.exists() and sha256(archive) == want):
        downloads.mkdir(parents=True, exist_ok=True)
        part = archive.with_name(name + ".part")
        fetch(url, part)
        got = sha256(part)
        if got != want:
            part.unlink()
            sys.exit(f"build_runtime: {what} has SHA-256 {got}, but its pin expects {want}. Not unpacking it.")
        part.replace(archive)
    return archive


def install_python(pins: dict, t: dict, stage: Path, downloads: Path, fetch=download) -> None:
    """Unpacks the pinned python-build-standalone archive into stage/python, after checking its SHA-256. A verified
    archive stays in downloads, so a rebuild does not fetch it again."""
    version, release = pins["PYTHON_VERSION"], pins["PYTHON_BUILD"]
    name = f"cpython-{version}+{release}-{t['platform']}-install_only_stripped.tar.gz"
    archive = fetch_pinned(f"https://github.com/astral-sh/python-build-standalone/releases/download/{release}/"
                           f"{urllib.parse.quote(name)}", name, pins[sha_key(t)],
                           f"the Python archive for {t['platform']} ({sha_key(t)})", downloads, fetch)
    stage.mkdir(parents=True)
    with tarfile.open(archive) as tar:
        tar.extractall(stage, filter=safe_member)


# evermore: ap-soeclient and the two libraries its repository takes as git submodules, each a GitHub source archive
# pinned by commit and SHA-256 in helper/pins.env: (pin prefix, repository, folder in the client's source tree).
SOECLIENT_SOURCES = [("SOECLIENT", "black-sliver/ap-soeclient", "."),
                     ("APCLIENTPP", "black-sliver/apclientpp", "subprojects/apclientpp"),
                     ("WSWRAP", "black-sliver/wswrap", "subprojects/wswrap")]
SOECLIENT_PATCH = ROOT / "packaging" / "soeclient.patch"
SOECLIENT_INCLUDES = ["subprojects/json/include", "subprojects/valijson/include", "subprojects/wswrap/include",
                      "subprojects/apclientpp", "subprojects/asio/include", "subprojects/websocketpp"]
# The client's own build-native.sh and build-cross-mingw.sh flags.
SOECLIENT_FLAGS = ["-std=c++17", "-Os", "-fexceptions", "-Wno-deprecated-declarations", "-DASIO_STANDALONE",
                   "-DWSWRAP_SEND_EXCEPTIONS", '-DGAME_H="games/soe/soe.hpp"', "src/main.cpp", "src/games/soe/soe.cpp"]
# macOS: (slice, OpenSSL target, oldest macOS). The client uses std::filesystem, which needs 10.15.
MAC_SLICES = [("arm64", "darwin64-arm64-cc", "11.0"), ("x86_64", "darwin64-x86_64-cc", "10.15")]
MSYS = Path("C:/msys64")  # Windows: MSYS2's UCRT64 toolchain (gcc, make, perl, zlib), as on GitHub's runners
MSYS2_PACKAGES = ROOT / "packaging" / "msys2-packages.txt"
MSYS2_REPO = "https://repo.msys2.org/"
MSYS2_HOSTS = {"repo.msys2.org"}


def install_msys2_toolchain(fetch=download) -> None:
    """Installs the exact package files in packaging/msys2-packages.txt, each checked against its SHA-256, with
    pacman -U: no repository sync, so no partial upgrade and nothing unpinned. A missing file stops the build."""
    if sys.platform != "win32":
        sys.exit("build_runtime: --msys2-toolchain is for Windows only")
    files = []
    for line in MSYS2_PACKAGES.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        want, path = line.split()
        name = path.rsplit("/", 1)[-1]
        files.append(fetch_pinned(MSYS2_REPO + urllib.parse.quote(path), name, want, f"MSYS2 package {name}",
                                  B / "downloads" / "msys2", lambda url, dest: fetch(url, dest, MSYS2_HOSTS)))
    build(["pacman", "-U", "--noconfirm", "--needed", *(msys_path(f) for f in files)], ROOT)


def unpack_source(archive: Path, dest: Path) -> None:
    """Unpacks a GitHub source archive's single top folder as dest."""
    with tempfile.TemporaryDirectory(dir=dest.parent.parent) as tmp, tarfile.open(archive) as tar:
        tar.extractall(tmp, filter=safe_member)
        (top,) = Path(tmp).iterdir()
        dest.parent.mkdir(parents=True, exist_ok=True)
        remove(dest)
        shutil.move(top, dest)


def soeclient_sources(pins: dict, work: Path, downloads: Path, fetch=download) -> Path:
    """The client's source tree in work/src, every archive checked against its pin, with pallago's patch applied."""
    src = work / "src"
    for key, repo, folder in SOECLIENT_SOURCES:
        commit = pins[f"{key}_COMMIT"]
        archive = fetch_pinned(f"https://github.com/{repo}/archive/{commit}.tar.gz", f"{repo.split('/')[1]}-{commit}.tar.gz",
                               pins[f"{key}_SHA256"], f"{repo} at {commit} ({key}_SHA256)", downloads, fetch)
        unpack_source(archive, (src / folder).resolve() if folder != "." else src)
    # Its own repository: inside pallago's, git apply would read the paths from pallago's root and skip them silently.
    run("git", "init", "--quiet", cwd=src)
    # git apply changes nothing unless every hunk applies; --check first only makes the message plain.
    check = subprocess.run(["git", "apply", "--check", str(SOECLIENT_PATCH)], cwd=src, capture_output=True, text=True)
    if check.returncode:
        sys.exit(f"build_runtime: packaging/soeclient.patch does not apply to ap-soeclient {pins['SOECLIENT_COMMIT']}:\n"
                 f"{check.stderr}")
    run("git", "apply", SOECLIENT_PATCH, cwd=src)
    applied = sum(p.read_text(encoding="utf-8").count("// pallago:") for p in
                  (src / "src" / "main.cpp", src / "subprojects" / "wswrap" / "include" / "wswrap_websocketpp.hpp"))
    if applied != SOECLIENT_PATCH.read_text(encoding="utf-8").count("// pallago:"):
        sys.exit("build_runtime: packaging/soeclient.patch did not apply in full")
    return src


def msys_path(path: Path) -> str:
    """C:\\a\\b as MSYS2's /c/a/b; MSYS2 turns it back for the native compiler."""
    drive, rest = os.path.splitdrive(str(path.resolve()))
    return f"/{drive.rstrip(':').lower()}{rest.replace(os.sep, '/')}"


def build(cmd: list, cwd: Path, env: dict | None = None) -> None:
    """Runs a build command; on Windows inside MSYS2's UCRT64 shell, where OpenSSL's Configure and make expect to be."""
    if sys.platform != "win32":
        run(*cmd, cwd=cwd, env=env)
        return
    import shlex
    bash = MSYS / "usr" / "bin" / "bash.exe"
    if not bash.exists():
        sys.exit(f"build_runtime: {bash} is missing; the soeclient build needs MSYS2 with mingw-w64-ucrt-x86_64-gcc, "
                 "mingw-w64-ucrt-x86_64-zlib, make and perl")
    run(bash, "-lc", shlex.join(str(c) for c in cmd), cwd=cwd,
        env={**(env or os.environ), "MSYSTEM": "UCRT64", "CHERE_INVOKING": "1"})


def build_openssl(src: Path, prefix: Path, target: str, env: dict) -> None:
    """A static OpenSSL, only the two libraries and their headers. no-autoload-config: otherwise it reads an
    openssl.cnf from a folder fixed at build time, which on a player's computer anyone might create."""
    p = msys_path(prefix) if sys.platform == "win32" else str(prefix)
    build(["perl", "Configure", target, "no-shared", "no-tests", "no-docs", "no-apps", "no-module",
           "no-autoload-config", f"--prefix={p}", "--libdir=lib"], src, env)
    build(["make", f"-j{os.cpu_count() or 2}", "build_libs"], src, env)
    build(["make", "install_dev"], src, env)


def build_soeclient(pins: dict, dest: Path, cacert: Path, fetch=download) -> None:
    """dest/soeclient (soeclient.exe on Windows), statically linked against the pinned OpenSSL, with cacert.pem (the
    bundled certifi's) and both licences beside it. macOS gets one universal binary of both slices."""
    work, downloads = B / "soeclient", B / "downloads"
    remove(work)
    work.mkdir(parents=True)
    src = soeclient_sources(pins, work, downloads, fetch)
    version = pins["OPENSSL_VERSION"]
    openssl = fetch_pinned(f"https://github.com/openssl/openssl/releases/download/openssl-{version}/"
                           f"openssl-{version}.tar.gz", f"openssl-{version}.tar.gz", pins["OPENSSL_SHA256"],
                           f"OpenSSL {version} (OPENSSL_SHA256)", downloads, fetch)
    exe = "soeclient.exe" if sys.platform == "win32" else "soeclient"
    if sys.platform == "darwin":
        slices = [(arch, target, ["clang++", "-arch", arch, f"-mmacosx-version-min={floor}", "-flto"],
                   {**os.environ, "MACOSX_DEPLOYMENT_TARGET": floor}, ["-lz"]) for arch, target, floor in MAC_SLICES]
    elif sys.platform == "win32":
        slices = [("x86_64", "mingw64", ["g++", "-static", "-static-libgcc", "-static-libstdc++"], None,
                   ["-lz", "-lcrypt32", "-lws2_32", "-lgdi32", "-luser32", "-ladvapi32", "-pthread"])]
    else:
        slices = [("x86_64", "linux-x86_64", ["g++", "-static-libgcc", "-static-libstdc++", "-flto"], None,
                   ["-lz", "-pthread", "-ldl"])]
    built = []
    for arch, target, compiler, env, libs in slices:
        ossl_src, prefix = work / f"openssl-{arch}", work / f"openssl-{arch}-install"
        unpack_source(openssl, ossl_src)
        build_openssl(ossl_src, prefix, target, env)
        lib = prefix / "lib"
        out = work / f"{exe}-{arch}"
        if sys.platform == "win32":
            lib, out_arg, inc = msys_path(lib), msys_path(out), msys_path(prefix / "include")
        else:
            lib, out_arg, inc = str(lib), str(out), str(prefix / "include")
        build([*compiler, *SOECLIENT_FLAGS, *(f"-I{i}" for i in SOECLIENT_INCLUDES), f"-I{inc}",
               f"{lib}/libssl.a", f"{lib}/libcrypto.a", *libs, "-o", out_arg], src, env)
        build(["strip", out_arg], src, env)
        built.append(out)
    remove(dest)
    dest.mkdir(parents=True)
    if sys.platform == "darwin":
        run("lipo", "-create", *built, "-output", dest / exe)
    else:
        shutil.copy(built[0], dest / exe)
    shutil.copy(cacert, dest / "cacert.pem")
    shutil.copy(src / "LICENSE", dest / "LICENSE")
    shutil.copy(work / f"openssl-{slices[0][0]}" / "LICENSE.txt", dest / "OPENSSL-LICENSE.txt")
    print(f"soeclient: {(dest / exe).stat().st_size / 1e6:.1f} MB")


def build_python(pins: dict, t: dict, requirements: Path, constraints: list, find_links: list) -> Path:
    stage = B / t["stage"] / "python"
    install_python(pins, t, stage.parent, B / "downloads")
    if not stage.is_dir():
        sys.exit(f"build_runtime: the Python archive for {t['platform']} has no python/ folder")
    strip(stage, t["strip"])
    sp = stage / t["site"]
    run("uv", "pip", "install", "--quiet", "--python-version", "3.13", "--python-platform", t["platform"],
        "--only-binary", ":all:", "--target", sp, "-r", requirements, *constraints, *find_links, "setuptools<81")
    for scripts in ("bin", "Scripts"):  # console scripts carry build-machine paths and are not needed
        remove(sp / scripts)
    for cache in list(stage.rglob("__pycache__")):  # compileall rebuilds them at the end
        remove(cache)
    return stage


def build_lupa_wheel(pins: dict, out: Path, fetch=download) -> Path:
    """PyPI has no macOS x86_64 wheel for lupa, so this builds one from the checked sdist into out."""
    out.mkdir(parents=True, exist_ok=True)
    for stale in out.glob("lupa-*.whl"):  # a wheel from an earlier pin would make two
        stale.unlink()
    name = f"lupa-{pins['LUPA_VERSION']}.tar.gz"
    with tempfile.TemporaryDirectory() as tmp:
        archive = Path(tmp) / name
        fetch(f"https://files.pythonhosted.org/packages/source/l/lupa/{name}", archive, PYPI_HOSTS)
        got = sha256(archive)
        if got != pins["LUPA_SDIST_SHA256"]:
            sys.exit(f"build_runtime: {name} has SHA-256 {got}, but helper/pins.env expects "
                     f"{pins['LUPA_SDIST_SHA256']} (LUPA_SDIST_SHA256). Not building it.")
        with tarfile.open(archive) as tar:
            tar.extractall(tmp, filter=safe_member)
        # The x86_64 flags make the build target x86_64 from an arm64 Mac, as the wheel's platform tag needs.
        env = {**os.environ, "ARCHFLAGS": "-arch x86_64", "_PYTHON_HOST_PLATFORM": "macosx-11.0-x86_64",
               "MACOSX_DEPLOYMENT_TARGET": "11.0"}
        run("uv", "build", "--wheel", "--quiet", *PINNED_BUILD, "--python", dev.venv_python(DEV), "--out-dir", out,
            Path(tmp) / f"lupa-{pins['LUPA_VERSION']}", env=env)
    wheels = list(out.glob("lupa-*-macosx_*_x86_64.whl"))
    if len(wheels) != 1:
        sys.exit(f"build_runtime: expected one lupa x86_64 wheel, found {[p.name for p in wheels]}")
    return wheels[0]


def drop_lupa_build_sources(site_packages: Path) -> None:
    """Removes lupa's Cython sources (*.c, *.pyx) and uv's install-cache record. The slices' generated C differs by
    build paths and config, so fuse.py cannot join them; the runtime loads only the .so files."""
    lupa = site_packages / "lupa"
    if not lupa.is_dir():
        sys.exit(f"build_runtime: no lupa package in {site_packages}")
    for path in [*lupa.glob("*.c"), *lupa.glob("*.pyx")]:
        path.unlink()
    # uv writes this record only for a wheel installed from a local file, so the PyPI arm64 slice never has it.
    for cache in site_packages.glob("lupa-*.dist-info/uv_cache.json"):
        cache.unlink()


def build_speedups(dest: Path) -> None:
    """Builds Archipelago's _speedups extension with the dev venv's Cython and the host compiler."""
    ap = DEV / "Archipelago"
    with tempfile.TemporaryDirectory() as tmp:
        for f in ("_speedups.pyx", "intset.h", "_speedups.pyxbld"):
            if (ap / f).exists():
                shutil.copy(ap / f, tmp)
        env = {**os.environ, "SKIP_REQUIREMENTS_UPDATE": "1"}
        if sys.platform == "darwin":
            env["ARCHFLAGS"] = "-arch arm64 -arch x86_64"
        run(dev.venv_python(DEV), "-m", "Cython.Build.Cythonize", "-b", "-i", "_speedups.pyx", cwd=tmp, env=env)
        built = [p for p in Path(tmp).iterdir() if p.name.startswith("_speedups") and p.suffix in (".so", ".pyd")]
        if len(built) != 1:
            sys.exit(f"build_runtime: expected one built _speedups, found {[p.name for p in built]}")
        shutil.copy(built[0], dest)
    if sys.platform == "darwin":
        archs = subprocess.run(["lipo", "-archs", str(dest / built[0].name)], check=True, capture_output=True,
                               text=True).stdout.split()
        print(f"_speedups slices: {' '.join(archs)}")
        if not {"arm64", "x86_64"} <= set(archs):
            sys.exit("build_runtime: _speedups is not universal2")


def copy_helper(root: Path, rt: Path) -> None:
    """The helper scripts and the game hooks package, beside each other in rt/helper; tests stay out."""
    (rt / "helper").mkdir()
    for f in sorted((root / "helper").glob("*.py")):
        if not f.name.startswith("test_"):
            shutil.copy(f, rt / "helper")
    shutil.copytree(root / "helper" / "hooks", rt / "helper" / "hooks",
                    ignore=shutil.ignore_patterns("__pycache__", "test_*"))


def main() -> int:
    pins = dev.read_pins(ROOT / "helper" / "pins.env")
    if sys.argv[1:] == ["--soeclient-only"]:  # evermore: for `mise run dev`, with the dev venv's certifi
        (cacert,) = (DEV / "venv").glob("**/site-packages/certifi/cacert.pem")
        build_soeclient(pins, DEV / "soeclient", cacert)
        return 0
    if sys.argv[1:] == ["--msys2-toolchain"]:
        install_msys2_toolchain()
        return 0
    dev.check_uv(pins)
    run(sys.executable, ROOT / "helper" / "dev.py", "setup", "--no-native-client")  # build_soeclient is below
    plan = targets()

    for path in [RT, B / "wheels", *(B / t["stage"] for t in plan)]:  # a failed run can leave any of these behind
        remove(path)
    B.mkdir(exist_ok=True)
    # Cython only builds _speedups (below). Its arm64 and x86_64 wheels differ in file names, so it cannot be fused.
    lines = (DEV / "requirements.txt").read_bytes().splitlines(keepends=True)
    requirements = B / "requirements-runtime.txt"
    kept = b"".join(l for l in lines if not re.match(rb"(?i)cython[^A-Za-z0-9_.\r\n-]", l))
    requirements.write_bytes(wheel_git_requirements(kept, build_git_wheel))

    constraints, find_links = [], []
    if len(plan) == 2:
        # fuse.py needs both macOS slices to hold the same versions, and some packages stop shipping x86_64 wheels
        # before arm64 ones (cryptography), so the x86_64 resolution pins both.
        build_lupa_wheel(pins, B / "wheels")
        find_links = ["--find-links", B / "wheels"]
        lock = B / "constraints-macos.txt"
        run("uv", "pip", "compile", "--quiet", "--python-version", "3.13", "--python-platform", plan[1]["platform"],
            "--only-binary", ":all:", "--no-header", "--no-annotate", *find_links, "-o", lock, requirements)
        constraints = ["-c", lock]
    stages = []
    for t in plan:
        stage = build_python(pins, t, requirements, constraints, find_links)
        if len(plan) == 2:  # macOS: both slices, so fuse.py sees the same files
            drop_lupa_build_sources(stage / t["site"])
        stages.append(stage)
    if len(stages) == 2:
        run(sys.executable, ROOT / "packaging" / "fuse.py", stages[0], stages[1], RT / "python")
    else:
        RT.mkdir(parents=True)
        shutil.move(stages[0], RT / "python")
    for t in plan:
        remove(B / t["stage"])

    ap = RT / "Archipelago"
    ap.mkdir()
    archive = subprocess.run(["git", "-C", str(DEV / "Archipelago"), "archive", pins["AP_COMMIT"]],
                             check=True, capture_output=True).stdout
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(ap, filter="tar")
    shutil.copytree(DEV / "Archipelago" / "worlds" / "tracker", ap / "worlds" / "tracker",
                    ignore=shutil.ignore_patterns("__pycache__"))  # the dev venv's bytecode holds dev paths
    build_speedups(ap)
    for f in ("_speedups.pyx", "_speedups.pyxbld"):
        remove(ap / f)

    copy_helper(ROOT, RT)
    (RT / "bridge").mkdir()
    shutil.copy(ROOT / "bridge" / "ra_bizhawk_bridge.py", RT / "bridge")  # beside helper/, as HelperConfig expects
    shutil.copy(ROOT / "bridge" / "ra_mmbn3_shim.py", RT / "bridge")
    shutil.copy(ROOT / "bridge" / "ra_lua_host.py", RT / "bridge")
    (RT / "games").mkdir()
    for f in sorted((ROOT / "games").glob("*.json")):  # rom-games: beside helper/, where play.py's GAMES_DIR points
        shutil.copy(f, RT / "games")
    # evermore: the CA bundle is the runtime's own certifi; the client must find one to check room certificates.
    (cacert,) = (RT / "python").glob("**/site-packages/certifi/cacert.pem")
    build_soeclient(pins, RT / "soeclient", cacert)

    py = RT / "python" / ("python.exe" if sys.platform == "win32" else "bin/python3.13")
    # PYTHONDONTWRITEBYTECODE: otherwise the modules compileall itself imports get timestamp .pyc files first,
    # which go stale when an installer resets file times.
    run(py, "-m", "compileall", "-q", "-j0", "--invalidation-mode", "unchecked-hash",
        RT / "python", RT / "Archipelago", RT / "helper", RT / "bridge",
        env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})

    for part in ("python", "Archipelago", "helper", "bridge", "soeclient"):
        size = sum(p.stat().st_size for p in (RT / part).rglob("*") if p.is_file() and not p.is_symlink())
        print(f"{size / 1e6:8.1f} MB  {RT / part}")
    (RT / ".complete").touch()  # last step: a runtime without it is partial
    return 0


if __name__ == "__main__":
    sys.exit(main())
