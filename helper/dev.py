#!/usr/bin/env python3
"""Dev tooling for helper/, on macOS, Linux and Windows. Standard library only.

  dev.py setup [--no-native-client]  build helper/.dev (Archipelago, Universal Tracker, Python venv, and the
                            Secret of Evermore client; the flag, or CI set, skips the client)
  dev.py test [args...]     run the helper unittest suite
  dev.py bridge-test [args] run the bridge tests (bridge/test_*.py, needs AP_SRC, set here from setup)

Run it through helper/setup-dev.sh, helper/setup-dev.ps1, helper/test.sh or helper/test.ps1.
"""

import hashlib
import io
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HELPER = Path(__file__).resolve().parent
REPO = HELPER.parent
DEV = HELPER / ".dev"
AP = DEV / "Archipelago"
UT_URL = "https://github.com/FarisTheAncient/Archipelago.git"
AP_URL = "https://github.com/ArchipelagoMW/Archipelago.git"
# Packages that Archipelago's requirements files pull in but that pallago does not run. pallago imports worlds,
# shuffles, hosts and tracks; it never runs Archipelago's game clients or its Kivy launcher.
#   kivy, kivymd, pyshortcuts: the launcher and its desktop shortcuts.
#   pymem, pymemoryeditor, dolphin-memory-engine: read and write a running game's memory, for a client only
#     (kh2, jakanddaxter, tww's TWWClient.py).
#   mpyq: StarCraft II replay reading for the sc2 client (worlds/_sc2common); it has no wheel for any target.
#   portpicker, aiohttp, loguru, nest-asyncio: only the sc2 client imports them (worlds/sc2/client.py and
#     worlds/_sc2common/bot), and no community world does when it loads. protobuf stays (see runtime_requirements).
#   factorio-rcon-py: only the Factorio client (worlds/factorio/Client.py).
SKIPPED_REQUIREMENTS = re.compile(
    rb"(?i)^(kivy|kivymd|pyshortcuts|pymem|pymemoryeditor|dolphin-memory-engine|mpyq|portpicker|aiohttp|loguru"
    rb"|nest-asyncio|factorio-rcon-py)([^A-Za-z0-9_.-]|$)")
# Network git commands are retried: one GitHub connection timeout failed whole CI runs. A transfer that stalls
# under 1 KB/s for 60 s fails instead of hanging; git has no setting for its connect phase, which the OS bounds.
GIT_TRIES = 4
GIT_NETWORK = ("-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=60")
NETWORK_ERRORS = ("unable to access", "could not resolve host", "failed to connect", "connection timed out",
                  "connection reset", "early eof", "rpc failed", "remote end hung up")


def git(args: list[str], sleep=time.sleep, run=subprocess.run) -> None:
    """Runs a git command that uses the network, retrying a network failure with a growing pause."""
    for attempt in range(1, GIT_TRIES + 1):
        result = run(["git", *GIT_NETWORK, *args], stderr=subprocess.PIPE, text=True, encoding="utf-8",
                     errors="replace")
        sys.stderr.write(result.stderr)
        if result.returncode == 0:
            return
        if attempt == GIT_TRIES or not any(e in result.stderr.lower() for e in NETWORK_ERRORS):
            raise subprocess.CalledProcessError(result.returncode, result.args, stderr=result.stderr)
        print(f"dev.py: git failed on the network; trying again in {5 * attempt} s", file=sys.stderr)
        sleep(5 * attempt)


def read_pins(path: Path) -> dict[str, str]:
    pins = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        key, _, value = line.partition("=")
        pins[key.strip()] = value.strip()
    return pins


def check_uv(pins: dict[str, str]) -> None:
    """uv resolves what gets installed, so only the pinned uv may run it."""
    have = subprocess.run(["uv", "--version"], check=True, capture_output=True, text=True).stdout.split()[1]
    want = pins["UV_VERSION"]
    if have != want:
        sys.exit(f"uv {have} is not the pinned uv {want} (helper/pins.env). Install it with "
                 f"`curl -LsSf https://astral.sh/uv/{want}/install.sh | sh` (Windows: "
                 f"`powershell -c \"irm https://astral.sh/uv/{want}/install.ps1 | iex\"`), "
                 f"or `uv self update {want}` if uv came from that installer.")


def venv_python(dev: Path) -> Path:
    if os.name == "nt":
        return dev / "venv" / "Scripts" / "python.exe"
    return dev / "venv" / "bin" / "python"


def filter_requirements(data: bytes) -> bytes:
    # Works on raw bytes and keeps each line's own line ending, so the output matches what grep produced.
    return b"".join(line for line in io.BytesIO(data) if not SKIPPED_REQUIREMENTS.match(line))


def runtime_requirements(ap: Path, pins: dict[str, str]) -> bytes:
    """What both runtimes install: Archipelago's requirements and every world's own requirements.txt, filtered,
    plus the pinned packages pallago adds itself (snes-sni: requests, which Archipelago gets only through the
    skipped Kivy; lupa, the Lua games' runtime; attrs and psutil, below)."""
    files = [ap / "requirements.txt", *sorted(ap.glob("worlds/*/requirements.txt"))]
    # A blank line after each file ends a trailing "\\" continuation (worlds/soe's file ends with one).
    data = b"".join(filter_requirements(f.read_bytes()).rstrip(b"\r\n") + b"\n\n" for f in files)
    # Community worlds import attrs, psutil and protobuf (worlds/_sc2common's pin) when they load; keep them.
    return data + (f"requests=={pins['REQUESTS_VERSION']}\nlupa=={pins['LUPA_VERSION']}\n"
                   f"attrs=={pins['ATTRS_VERSION']}\npsutil=={pins['PSUTIL_VERSION']}\n").encode()


def install_universal_tracker(pins: dict[str, str], tracker: Path) -> None:
    # TemporaryDirectory copes with git's read-only files on Windows; a plain rmtree does not.
    with tempfile.TemporaryDirectory() as tmp:
        ut = Path(tmp) / "ut"
        git(["clone", "--depth", "1", "--branch", pins["UT_TAG"], UT_URL, str(ut)])
        head = subprocess.run(["git", "-C", str(ut), "rev-parse", "HEAD"], check=True,
                              capture_output=True, text=True).stdout.strip()
        if head != pins["UT_COMMIT"]:
            sys.exit(f"Universal Tracker tag {pins['UT_TAG']} is not {pins['UT_COMMIT']}")
        if tracker.exists():
            shutil.rmtree(tracker)
        shutil.copytree(ut / "worlds" / "tracker", tracker)
        (tracker / ".ut-commit").write_text(pins["UT_COMMIT"] + "\n", encoding="utf-8")


SOECLIENT_DIR = DEV / "soeclient"
# Everything build_soeclient reads from pins.env: each source's commit and checksum, and OpenSSL.
SOECLIENT_PINS = [f"{k}_{s}" for k in ("SOECLIENT", "APCLIENTPP", "WSWRAP") for s in ("COMMIT", "SHA256")] + [
    "OPENSSL_VERSION", "OPENSSL_SHA256"]
SOECLIENT_PATCH = REPO / "packaging" / "soeclient.patch"


def soeclient_stamp(pins: dict[str, str]) -> str:
    patch = hashlib.sha256(SOECLIENT_PATCH.read_bytes()).hexdigest()
    return "".join(f"{k}={pins[k]}\n" for k in SOECLIENT_PINS) + f"patch={patch}\n"


def build_native_client(pins: dict[str, str], skip: bool, run=subprocess.run) -> None:
    """evermore: builds helper/.dev/soeclient, which a dev checkout needs only for Secret of Evermore. It never
    fails setup: a failed build is a warning, and the stamp is written only after a good one."""
    if skip or os.environ.get("CI"):
        print("Secret of Evermore client: skipped (" + ("--no-native-client" if skip else "CI is set") + ")")
        return
    exe = SOECLIENT_DIR / ("soeclient.exe" if os.name == "nt" else "soeclient")
    stamp_file, stamp = SOECLIENT_DIR / ".built", soeclient_stamp(pins)
    if exe.exists() and stamp_file.exists() and stamp_file.read_text(encoding="utf-8") == stamp:
        print("Secret of Evermore client: up to date")
        return
    print("Secret of Evermore client: building (a few minutes; it compiles OpenSSL)", flush=True)
    try:
        run([sys.executable, str(REPO / "packaging" / "build_runtime.py"), "--soeclient-only"], check=True)
        stamp_file.write_text(stamp, encoding="utf-8")
    except (subprocess.CalledProcessError, OSError) as error:
        windows = " On Windows it needs MSYS2 with mingw-w64-ucrt-x86_64-gcc, zlib, make and perl in C:\\msys64." \
            if os.name == "nt" else ""
        print(f"warning: the Secret of Evermore client did not build ({error}). Only Secret of Evermore is "
              f"affected; the rest of setup is done.{windows} To try again, run `mise run setup`.", file=sys.stderr)


def setup(native_client: bool = True) -> int:
    pins = read_pins(HELPER / "pins.env")
    DEV.mkdir(parents=True, exist_ok=True)

    if not (AP / ".git").is_dir():
        git(["clone", "--filter=blob:none", AP_URL, str(AP)])
    git(["-C", str(AP), "checkout", "--quiet", pins["AP_COMMIT"]])  # a blob:none clone fetches the files here

    tracker = AP / "worlds" / "tracker"
    ut_marker = tracker / ".ut-commit"
    current_ut = ut_marker.read_text(encoding="utf-8").strip() if ut_marker.exists() else ""
    if current_ut != pins["UT_COMMIT"]:
        install_universal_tracker(pins, tracker)

    (AP / "Players").mkdir(exist_ok=True)

    py = venv_python(DEV)
    if not py.exists():
        subprocess.run(["uv", "venv", "--python", pins["PYTHON_VERSION"], str(DEV / "venv")], check=True)

    data = runtime_requirements(AP, pins)
    (DEV / "requirements.txt").write_bytes(data)
    stamp = f"archipelago={pins['AP_COMMIT']} ut={pins['UT_COMMIT']} requirements={hashlib.sha256(data).hexdigest()}"
    installed = DEV / ".requirements-installed"
    current = installed.read_text(encoding="utf-8").strip() if installed.exists() else ""
    if current != stamp:
        check_uv(pins)
        subprocess.run(["uv", "pip", "install", "--python", str(py), "-r", str(DEV / "requirements.txt"),
                        "setuptools<81"], check=True)
        installed.write_text(stamp + "\n", encoding="utf-8")

    if not (AP / "host.yaml").exists():
        subprocess.run([str(py), "-c", "import settings; settings.get_settings()"], cwd=AP,
                       env={**os.environ, "SKIP_REQUIREMENTS_UPDATE": "1"}, check=True)

    print(f"Archipelago: {AP}")
    print(f"Python:      {py}")
    build_native_client(pins, skip=not native_client)
    return 0


def run_tests(extra: list[str]) -> int:
    # Tests load Archipelago's settings in-process: like Archipelago's own test setup, turn off its host.yaml autosave
    # at exit, and give it a temp user folder so nothing lands in the dev checkout (issue #62).
    boot = ("import sys, unittest, settings, play; settings.skip_autosave = True; play.use_user_dir(); "
            "unittest.main(module=None, argv=sys.argv)")
    with tempfile.TemporaryDirectory() as user_dir:
        os.mkdir(os.path.join(user_dir, "Players"))  # Universal Tracker requires it, as the helpers' own start makes it
        env = {**os.environ, "SKIP_REQUIREMENTS_UPDATE": "1", "PYTHONPATH": str(HELPER) + os.pathsep + ".",
               "PALLAGO_AP_USER_DIR": user_dir}
        cmd = [str(venv_python(DEV)), "-c", boot, "discover", "-s", str(HELPER), "-p", "test_*.py", *extra]
        return subprocess.run(cmd, cwd=AP, env=env).returncode


def run_bridge_tests(extra: list[str]) -> int:
    env = {**os.environ, "AP_SRC": str(AP)}
    cmd = [str(venv_python(DEV)), "-m", "unittest", "test_bridge", "test_mmbn3_shim", "test_lua_host", "test_lua_games",
           *extra]
    return subprocess.run(cmd, cwd=REPO / "bridge", env=env).returncode


def main(argv: list[str]) -> int:
    commands = ("setup", "test", "bridge-test")
    if not argv or argv[0] not in commands:
        print(f"usage: dev.py {{{'|'.join(commands)}}} [args...]", file=sys.stderr)
        return 2
    cmd, extra = argv[0], argv[1:]
    try:
        if cmd == "setup":
            return setup(native_client="--no-native-client" not in extra)
        if cmd == "test":
            return run_tests(extra)
        return run_bridge_tests(extra)
    except subprocess.CalledProcessError as error:
        return error.returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
