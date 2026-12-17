#!/usr/bin/env python3
"""Builds build/runtime/ for the OS it runs on: exactly what an app ships as its resources.

  build/runtime/python/        python-build-standalone CPython (macOS universal2, Linux or Windows x86_64)
  build/runtime/Archipelago/   pinned source + worlds/tracker, _speedups built, bytecode precompiled
  build/runtime/helper/*.py    every non-test helper script
  build/runtime/bridge/ra_bizhawk_bridge.py
  build/runtime/bridge/ra_mmbn3_shim.py
  build/runtime/games/*.json   one file per ROM game, beside helper/ where play.py reads it
  build/runtime/.complete      written last

Run it through packaging/build-runtime.sh or packaging/build-runtime.ps1. Standard library only.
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
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "helper"))
import dev  # noqa: E402  (helper/dev.py: pins and the dev venv)

B = ROOT / "build"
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
        run("uv", "build", "--wheel", "--quiet", "--out-dir", out, src)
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


# GitHub serves release assets from github.com, which redirects to one of these.
DOWNLOAD_HOSTS = {"github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com"}
MAX_ARCHIVE = 200_000_000  # each archive is 20 to 35 MB


def sha_key(t: dict) -> str:
    return "PYTHON_SHA256_" + t["platform"].upper().replace("-", "_")


def check_download_url(url: str) -> None:
    u = urllib.parse.urlsplit(url)
    if u.scheme != "https" or u.hostname not in DOWNLOAD_HOSTS:
        sys.exit(f"build_runtime: refusing to download from {url}: not a GitHub release host")


class GitHubOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        check_download_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url: str, dest: Path) -> None:
    check_download_url(url)
    print(f"Downloading {url}")
    with urllib.request.build_opener(GitHubOnly).open(url, timeout=60) as r, open(dest, "wb") as out:
        size = 0
        while chunk := r.read(1 << 20):
            size += len(chunk)
            if size > MAX_ARCHIVE:
                sys.exit(f"build_runtime: {url} is larger than {MAX_ARCHIVE} bytes")
            out.write(chunk)


def sha256(path: Path) -> str:
    with open(path, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def safe_member(member: tarfile.TarInfo, dest: str) -> tarfile.TarInfo:
    """The data filter refuses names and links that leave dest, but strips a leading slash; refuse that too."""
    if member.name.startswith(("/", "\\")) or os.path.isabs(member.name):
        raise tarfile.AbsolutePathError(member)
    return tarfile.data_filter(member, dest)


def install_python(pins: dict, t: dict, stage: Path, downloads: Path, fetch=download) -> None:
    """Unpacks the pinned python-build-standalone archive into stage/python, after checking its SHA-256. A verified
    archive stays in downloads, so a rebuild does not fetch it again."""
    version, release = pins["PYTHON_VERSION"], pins["PYTHON_BUILD"]
    name = f"cpython-{version}+{release}-{t['platform']}-install_only_stripped.tar.gz"
    want = pins[sha_key(t)]
    archive = downloads / name
    if not (archive.exists() and sha256(archive) == want):
        downloads.mkdir(parents=True, exist_ok=True)
        part = archive.with_name(name + ".part")
        fetch(f"https://github.com/astral-sh/python-build-standalone/releases/download/{release}/"
              f"{urllib.parse.quote(name)}", part)
        got = sha256(part)
        if got != want:
            part.unlink()
            sys.exit(f"build_runtime: the Python archive for {t['platform']} has SHA-256 {got}, but helper/pins.env "
                     f"expects {want} ({sha_key(t)}). Not unpacking it.")
        part.replace(archive)
    stage.mkdir(parents=True)
    with tarfile.open(archive) as tar:
        tar.extractall(stage, filter=safe_member)


def build_python(pins: dict, t: dict, requirements: Path, constraints: list) -> Path:
    stage = B / t["stage"] / "python"
    install_python(pins, t, stage.parent, B / "downloads")
    if not stage.is_dir():
        sys.exit(f"build_runtime: the Python archive for {t['platform']} has no python/ folder")
    strip(stage, t["strip"])
    sp = stage / t["site"]
    run("uv", "pip", "install", "--quiet", "--python-version", "3.13", "--python-platform", t["platform"],
        "--only-binary", ":all:", "--target", sp, "-r", requirements, *constraints, "setuptools<81")
    for scripts in ("bin", "Scripts"):  # console scripts carry build-machine paths and are not needed
        remove(sp / scripts)
    for cache in list(stage.rglob("__pycache__")):  # compileall rebuilds them at the end
        remove(cache)
    return stage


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


def main() -> int:
    pins = dev.read_pins(ROOT / "helper" / "pins.env")
    dev.check_uv(pins)
    run(sys.executable, ROOT / "helper" / "dev.py", "setup")
    plan = targets()

    for path in [RT, B / "wheels", *(B / t["stage"] for t in plan)]:  # a failed run can leave any of these behind
        remove(path)
    B.mkdir(exist_ok=True)
    # Cython only builds _speedups (below). Its arm64 and x86_64 wheels differ in file names, so it cannot be fused.
    lines = (DEV / "requirements.txt").read_bytes().splitlines(keepends=True)
    requirements = B / "requirements-runtime.txt"
    kept = b"".join(l for l in lines if not re.match(rb"(?i)cython[^A-Za-z0-9_.\r\n-]", l))
    requirements.write_bytes(wheel_git_requirements(kept, build_git_wheel))

    constraints = []
    if len(plan) == 2:
        # fuse.py needs both macOS slices to hold the same versions, and some packages stop shipping x86_64 wheels
        # before arm64 ones (cryptography), so the x86_64 resolution pins both.
        lock = B / "constraints-macos.txt"
        run("uv", "pip", "compile", "--quiet", "--python-version", "3.13", "--python-platform", plan[1]["platform"],
            "--only-binary", ":all:", "--no-header", "--no-annotate", "-o", lock, requirements)
        constraints = ["-c", lock]
    stages = [build_python(pins, t, requirements, constraints) for t in plan]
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

    (RT / "helper").mkdir()
    for f in sorted((ROOT / "helper").glob("*.py")):  # every helper script; tests stay out of the bundle
        if not f.name.startswith("test_"):
            shutil.copy(f, RT / "helper")
    (RT / "bridge").mkdir()
    shutil.copy(ROOT / "bridge" / "ra_bizhawk_bridge.py", RT / "bridge")  # beside helper/, as HelperConfig expects
    shutil.copy(ROOT / "bridge" / "ra_mmbn3_shim.py", RT / "bridge")
    (RT / "games").mkdir()
    for f in sorted((ROOT / "games").glob("*.json")):  # rom-games: beside helper/, where play.py's GAMES_DIR points
        shutil.copy(f, RT / "games")

    py = RT / "python" / ("python.exe" if sys.platform == "win32" else "bin/python3.13")
    # PYTHONDONTWRITEBYTECODE: otherwise the modules compileall itself imports get timestamp .pyc files first,
    # which go stale when an installer resets file times.
    run(py, "-m", "compileall", "-q", "-j0", "--invalidation-mode", "unchecked-hash",
        RT / "python", RT / "Archipelago", RT / "helper", RT / "bridge",
        env={**os.environ, "PYTHONDONTWRITEBYTECODE": "1"})

    for part in ("python", "Archipelago", "helper", "bridge"):
        size = sum(p.stat().st_size for p in (RT / part).rglob("*") if p.is_file() and not p.is_symlink())
        print(f"{size / 1e6:8.1f} MB  {RT / part}")
    (RT / ".complete").touch()  # last step: a runtime without it is partial
    return 0


if __name__ == "__main__":
    sys.exit(main())
