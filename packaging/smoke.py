"""Runs the bundled helpers from a runtime folder, using only that folder's Python.

Usage: python3 packaging/smoke.py --resources build/runtime [--arch arm64|x86_64]
--arch (macOS only) picks the slice of the universal2 Python; without it the native one runs.
The helper's environment mirrors HelperConfig.bundled in the app. Move the folder first to prove it relocates.
"""
import argparse
import json
import os
import platform
import subprocess
import sys
import tempfile
import time
from pathlib import Path

FIXTURE = Path(__file__).resolve().parent / "fixtures" / "emerald-seed100.jsonl"
IMPORT_CHECK = """
import sys, NetUtils, _speedups
assert 'pyximport' not in sys.modules, 'pyximport was loaded'
assert _speedups.__file__.startswith(sys.argv[1]), _speedups.__file__
"""
LUA_CHECK = """
import lupa.lua54 as l
r = l.LuaRuntime()
assert r.eval("_VERSION") == "Lua 5.4", r.eval("_VERSION")
assert r.eval("(5 >> 1) | 8") == 10
"""


def fail(msg: str, stderr: str = "") -> None:
    print(f"smoke: FAIL: {msg}", file=sys.stderr)
    if stderr:
        print(stderr[-3000:], file=sys.stderr)
    sys.exit(1)


def helper_env(res: Path, user_dir: str) -> dict:
    env = {k: v for k, v in os.environ.items() if not k.startswith("PYTHON")}
    env.update(SKIP_REQUIREMENTS_UPDATE="1", PYTHONPATH=str(res / "Archipelago"), PYTHONNOUSERSITE="1",
               PYTHONDONTWRITEBYTECODE="1", PALLAGO_AP_USER_DIR=user_dir)
    return env


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--resources", required=True)
    ap.add_argument("--arch", choices=["arm64", "x86_64"])
    a = ap.parse_args()
    res = Path(a.resources).resolve()
    py = res / ("python/python.exe" if os.name == "nt" else "python/bin/python3.13")
    if not py.exists():
        fail(f"{py} does not exist")
    cmd = ["arch", f"-{a.arch}", str(py)] if a.arch else [str(py)]
    user_dir = tempfile.mkdtemp(prefix="pallago-smoke-")
    env = helper_env(res, user_dir)

    r = subprocess.run([*cmd, "-c", IMPORT_CHECK, str(res / "Archipelago")], env=env, cwd=user_dir,
                       capture_output=True, text=True)
    if r.returncode:
        fail("import check", r.stderr)

    r = subprocess.run([*cmd, "-c", LUA_CHECK], env=env, cwd=user_dir, capture_output=True, text=True)
    if r.returncode:
        fail("lupa.lua54 did not run Lua 5.4 code", r.stderr)

    r = subprocess.run([*cmd, str(res / "helper/catalog.py"), "games"], env=env, cwd=user_dir,
                       capture_output=True, text=True, encoding="utf-8")
    if r.returncode or "Pokemon Emerald" not in json.loads(r.stdout or "{}").get("games", []):
        fail(f"catalog.py games did not list Pokemon Emerald: {r.stdout[:500]}", r.stderr)

    # rom-games: play.py reads the game files from games/ beside helper/.
    r = subprocess.run([*cmd, "-c", "import sys; sys.path.insert(0, sys.argv[1]); import play; print(len(play.rom_games()))",
                        str(res / "helper")], env=env, cwd=user_dir, capture_output=True, text=True)
    if r.returncode or r.stdout.strip() != str(len(list((res / "games").glob("*.json")))):
        fail(f"play.py did not read the game files in {res / 'games'}: {r.stdout[:200]}", r.stderr)

    # rom-games: every game's own client and patch handler has a hook module in helper/hooks/ that imports.
    hook_check = """
import sys
sys.path.insert(0, sys.argv[1])
import play
pairs = []
for g in play.rom_games().values():
    if g.get("link") == "own" and not g.get("needs_sni"):
        pairs.append((g["client"], "start"))
    if "patch" in g:
        pairs.append((g["patch"]["handler"], "patch"))
missing = sorted(f"{n}.{fn}" for n, fn in pairs if not hasattr(play.hook(n), fn))
if missing:
    print("missing: " + " ".join(missing))
    sys.exit(1)
print(len({n for n, _ in pairs}))
"""
    r = subprocess.run([*cmd, "-c", hook_check, str(res / "helper")], env=env, cwd=user_dir,
                       capture_output=True, text=True)
    if r.returncode:
        fail(f"game hooks did not import: {r.stdout[:500]}", r.stderr)
    print(f"game hooks: {r.stdout.strip()} hook modules import")

    r = subprocess.run([*cmd, "-c", "import sys; sys.path.insert(0, sys.argv[1]); import ra_bizhawk_bridge",
                        str(res / "bridge")], env=env, cwd=user_dir, capture_output=True, text=True)
    if r.returncode:
        fail("bridge import", r.stderr)

    # evermore: the Secret of Evermore client runs and checks a room's TLS certificate names the room's host.
    soeclient = res / "soeclient" / ("soeclient.exe" if os.name == "nt" else "soeclient")
    r = subprocess.run([*cmd, str(Path(__file__).resolve().parent / "smoke_soeclient.py"), str(soeclient)], env=env,
                       cwd=user_dir, capture_output=True, text=True, timeout=180)
    if r.returncode:
        fail(f"soeclient: {r.stdout[-500:]}", r.stderr)
    print(r.stdout.strip())

    marker = Path(tempfile.mkdtemp(prefix="pallago-marker-")) / "marker"
    marker.write_text("")
    marker_mtime = marker.stat().st_mtime
    lines = FIXTURE.read_text(encoding="utf-8")
    with tempfile.TemporaryFile(mode="w+", encoding="utf-8", errors="replace") as err:  # a file, not a pipe: noisy stderr must never block the helper
        t = time.perf_counter()
        proc = subprocess.Popen([*cmd, str(res / "helper/availability_helper.py")], stdin=subprocess.PIPE,
                                stdout=subprocess.PIPE, stderr=err, text=True, encoding="utf-8", cwd=user_dir, env=env)
        proc.stdin.write(lines)
        proc.stdin.close()
        first_line = proc.stdout.readline()
        first_reply = time.perf_counter() - t
        out = first_line + proc.stdout.read()
        proc.wait(timeout=120)
        err.seek(0)
        stderr = err.read()
    if proc.returncode:
        fail(f"helper exited {proc.returncode}", stderr)
    events = [json.loads(l) for l in out.splitlines()]
    if len(events) != 2 or any(e.get("event") != "available" for e in events):
        fail(f"expected 2 available events, got {events!r:.500}", stderr)
    first, second = set(events[0]["locations"]), set(events[1]["locations"])
    if not first or not first <= second:
        fail(f"first reply ({len(first)}) is not a non-empty subset of the second ({len(second)})", stderr)
    if not (Path(user_dir) / "host.yaml").exists():
        fail("host.yaml missing from the user dir", stderr)
    newer = [str(p) for p in res.rglob("*") if p.is_file() and p.stat().st_mtime > marker_mtime]
    if newer:
        fail(f"files under --resources changed during the run: {newer[:10]}", stderr)
    if first_reply >= 30:
        fail(f"first reply took {first_reply:.1f}s", stderr)
    print(f"smoke ok: arch={a.arch or platform.machine()} first reply {first_reply:.1f}s, {len(first)} then {len(second)} locations")


if __name__ == "__main__":
    main()
