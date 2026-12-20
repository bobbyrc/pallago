#!/usr/bin/env python3
"""Checks every game on the community list against pallago, without playing any of them.

  check.py run [--only ID,...] [--jobs N] [--work DIR]   download, verify, then test each world in a container
  check.py report RESULTS.json                            print the Markdown summary of a run

The host side is standard library only and never imports or runs a downloaded file: it downloads (GitHub release
hosts only, size-capped), hashes, and reads the zip's file list and manifest. Everything that runs a world's code
happens in in_container.py, inside a Podman container with no network. See README.md.
"""
import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
AP_DIR = REPO / "helper" / ".dev" / "Archipelago"

# Mirrors desktop/crates/pallago-core/src/community.rs. Keep them in step.
INDEX_URL = "https://raw.githubusercontent.com/silasary/apworlds/main/index.json"
MAX_WORLD_SIZE = 64 * 1024 * 1024
DOWNLOAD_HOSTS = ("github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com")
OLDER_TRIED = 3
MANIFEST_LIMIT = 64 * 1024
INDEX_LIMIT = 64 * 1024 * 1024

IMAGE = "localhost/pallago-community-check"
STAGES = ("load", "options", "settings", "inspect", "generate", "serve", "tracker")
# A container's limits. The Podman machine has 4 CPUs and 3.7 GiB; --jobs 2 leaves room for the machine itself.
MEMORY, CPUS, PIDS, SECONDS = "1400m", "1.5", "256", 420


# ---------- Picking: community::releases ----------

def version_key(version: str) -> list[int]:
    """community::version_key: each dot part's leading ASCII digits, 0 when none, trailing zeros dropped."""
    key = []
    for part in version.lstrip("vV").split("."):
        digits = re.match(r"[0-9]*", part).group()
        n = int(digits) if digits else 0
        key.append(n if n < 2 ** 64 else 0)  # Rust's u64 parse fails on overflow, then unwrap_or(0)
    while key and key[-1] == 0:
        key.pop()
    return key


def compatible(archipelago: list[int], minimum: str | None, maximum: str | None) -> bool:
    return (minimum is None or version_key(minimum) <= archipelago) and (
        maximum is None or version_key(maximum) >= archipelago)


def release_repo(url: str) -> str | None:
    """community::release_repo: "owner/repo" for an https GitHub release download URL."""
    prefix = "https://github.com/"
    if not url.startswith(prefix):
        return None
    parts = url[len(prefix):].split("/")
    ok = len(parts) >= 6 and parts[2] == "releases" and parts[3] == "download" and all(
        p and p not in (".", "..") for p in parts)
    return f"{parts[0]}/{parts[1]}" if ok else None


def _str(v, optional=False) -> bool:
    return isinstance(v, str) or (optional and v is None)


def _entry(raw) -> dict | None:
    """One `worlds` entry as serde reads RawEntry, or None where serde would fail and the entry is skipped."""
    if not isinstance(raw, dict):
        return None
    m = raw.get("metadata")
    size = raw.get("size")
    if not (_str(raw.get("world")) and isinstance(size, int) and not isinstance(size, bool) and 0 <= size < 2 ** 64
            and _str(raw.get("hash_sha256"), True) and isinstance(m, dict) and _str(m.get("id"))
            and _str(m.get("world_version")) and all(_str(m.get(k), True) for k in
                                                     ("created_at", "minimum_ap_version", "maximum_ap_version"))):
        return None
    flags = m.get("flags", [])
    if not (isinstance(flags, list) and all(isinstance(f, str) for f in flags)):
        return None
    return raw


def releases(index: bytes, archipelago_version: str) -> list[dict]:
    """community::releases: one release per world (the newest eligible version, with up to OLDER_TRIED older
    ones in "older"), sorted by game. Raises ValueError when the list can't be read."""
    data = json.loads(index)
    if not isinstance(data, dict) or not isinstance(data.get("worlds"), list):
        raise ValueError("The community list couldn't be read.")
    meta = data.get("meta") or {}
    for m in meta.values():
        if not (isinstance(m, dict) and _str(m.get("game", "")) and _str(m.get("description", ""))
                and isinstance(m.get("authors", []), list) and all(_str(a) for a in m.get("authors", []))):
            raise ValueError("The community list couldn't be read.")
    archipelago = version_key(archipelago_version)
    eligible: dict[str, list[dict]] = {}
    for raw in data["worlds"]:
        e = _entry(raw)
        if e is None:
            continue
        m = e["metadata"]
        if (e.get("hash_sha256") is None or "prerelease" in m.get("flags", [])
                or not compatible(archipelago, m.get("minimum_ap_version"), m.get("maximum_ap_version"))
                or release_repo(e["world"]) is None):
            continue
        eligible.setdefault(m["id"], []).append(e)
    out = []
    for entries in eligible.values():
        # Newest first; a missing created_at sorts below any date, as Rust's None < Some. Stable, like sort_by.
        entries.sort(key=lambda e: (version_key(e["metadata"]["world_version"]),
                                    (e["metadata"].get("created_at") is not None,
                                     e["metadata"].get("created_at") or "")), reverse=True)
        versions = [to_release(e, meta) for e in entries[:1 + OLDER_TRIED]]
        versions[0]["older"] = versions[1:]
        out.append(versions[0])
    out.sort(key=lambda r: (r["game"].lower(), r["id"]))
    return out


def to_release(e: dict, meta: dict) -> dict:
    m = e["metadata"]
    info = meta.get(m["id"])
    game = (info or {}).get("game", "").strip()
    return {"id": m["id"], "game": game or m["id"], "version": m["world_version"], "url": e["world"],
            "size": e["size"], "sha256": e["hash_sha256"].lower(), "repo": release_repo(e["world"]),
            "after_dark": "after_dark" in m.get("flags", []), "unready": "unready" in m.get("flags", []),
            "older": []}


def archipelago_version(ap: Path) -> str:
    """catalog::archipelago_version: `__version__` from Utils.py, read without starting Python."""
    m = re.search(r'\n__version__ = "([A-Za-z0-9.-]+)"', (ap / "Utils.py").read_text(encoding="utf-8"))
    if not m:
        raise SystemExit(f"no __version__ in {ap / 'Utils.py'}")
    return m.group(1)


# ---------- Downloading: community::download ----------

class Refused(Exception):
    """Any failure but a mismatch: refused before downloading, or the download failed."""


class Mismatch(Exception):
    pass


def redirect_allowed(url: str) -> bool:
    p = urllib.parse.urlsplit(url)
    return p.scheme == "https" and p.hostname in DOWNLOAD_HOSTS


class _Redirects(urllib.request.HTTPRedirectHandler):
    max_redirections = 10

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not redirect_allowed(newurl):
            raise Refused(f"redirect to a host pallago doesn't download from: {urllib.parse.urlsplit(newurl).hostname}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


_opener = urllib.request.build_opener(_Redirects)
_opener.addheaders = [("User-Agent", "pallago-community-check")]


def http_get(url: str, limit: int) -> tuple[int, bytes]:
    """CommunityFetch::get: GitHub release redirects only, bodies past `limit` refused."""
    try:
        with _opener.open(url, timeout=60) as r:
            length = r.headers.get("Content-Length")
            if length and int(length) > limit:
                raise Refused("body over the limit")
            body = r.read(limit + 1)
            if len(body) > limit:
                raise Refused("body over the limit")
            return r.status, body
    except urllib.error.HTTPError as e:
        return e.code, b""
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        raise Refused(f"download failed: {e}")


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def fetch_allowed(get, url: str, size: int, limit: int) -> bytes:
    if release_repo(url) is None:
        raise Refused("not a GitHub release")
    if size > limit:
        raise Refused(f"too big ({size >> 20} MB; the limit is {limit >> 20} MB)")
    status, body = get(url, limit)
    if status != 200:
        raise Refused(f"download failed: HTTP {status}")
    return body


def download(get, release: dict) -> dict:
    """community::download with nothing installed: the newest file, else the newest older one that matches.
    Returns {"bytes", "version", "changed"} where "changed" is what the newest was changed to, or None.
    Raises Refused, or Mismatch when no version matched."""
    body = fetch_allowed(get, release["url"], release["size"], MAX_WORLD_SIZE)
    if len(body) == release["size"] and sha256_hex(body) == release["sha256"]:
        return {"bytes": body, "version": release["version"], "changed": None}
    changed = {"sha256": sha256_hex(body), "size": len(body)}
    for older in release["older"]:
        try:
            got = fetch_allowed(get, older["url"], older["size"], MAX_WORLD_SIZE)
        except Refused:
            raise  # not known whether an older one matches: pallago stops here too
        if len(got) == older["size"] and sha256_hex(got) == older["sha256"]:
            return {"bytes": got, "version": older["version"], "changed": changed}
    raise Mismatch(changed)


# ---------- The file: community::inspect ----------

def inspect(path: Path) -> dict:
    """community::inspect: the zip's one top-level package and its manifest's game and version. Reads the file
    list and archipelago.json only; nothing in it runs. Raises ValueError("not a valid game file")."""
    try:
        z = zipfile.ZipFile(path)
    except (zipfile.BadZipFile, OSError):
        raise ValueError("not a zip")
    with z:
        names = z.namelist()
        tops = sorted({n.split("/", 1)[0] for n in names if not n.startswith("__MACOSX/") and "/" in n})
        if len(tops) != 1:
            raise ValueError(f"{len(tops)} top-level folders: {', '.join(tops[:5])}")
        package = tops[0]
        if f"{package}/__init__.py" not in names and f"{package}/__init__.pyc" not in names:
            raise ValueError(f"{package} has no __init__.py")
        if not package or package.startswith(("_", ".")) or not all(c.isalnum() or c == "_" for c in package):
            raise ValueError(f"{package!r} isn't a Python package name")
        manifest = {}
        try:
            with z.open(f"{package}/archipelago.json") as f:
                manifest = json.loads(f.read(MANIFEST_LIMIT))
        except (KeyError, ValueError, OSError, zipfile.BadZipFile):
            pass
        if not isinstance(manifest, dict):
            manifest = {}

    def field(key):
        v = manifest.get(key)
        return v.strip() or None if isinstance(v, str) else None

    return {"package": package, "game": field("game"), "version": field("world_version")}


# ---------- The run ----------

def host_stage(release: dict, folder: Path, get=http_get) -> dict:
    """Downloads, verifies and inspects one world into folder/in. Returns its result record."""
    rec = {"id": release["id"], "game": release["game"], "listed_version": release["version"],
           "url": release["url"], "after_dark": release["after_dark"], "unready": release["unready"],
           "stages": {}}
    try:
        got = download(get, release)
    except Mismatch as e:
        rec["mismatch"] = e.args[0]
        rec["stages"]["download"] = {"status": "failed", "error": "changed after it was listed; no older version matches"}
        return rec
    except Refused as e:
        rec["stages"]["download"] = {"status": "failed", "error": str(e)}
        return rec
    rec["version"] = got["version"]
    if got["changed"]:
        rec["mismatch"] = got["changed"]
    rec["stages"]["download"] = {"status": "ok"}
    inbox = folder / "in"
    inbox.mkdir(parents=True)
    path = inbox / "world.apworld"
    path.write_bytes(got["bytes"])
    try:
        world = inspect(path)
    except ValueError as e:
        rec["stages"]["install"] = {"status": "failed", "error": f"Couldn't load: not a valid game file ({e})"}
        return rec
    # community::install names it <package>.apworld, the name Archipelago imports it by.
    path.rename(inbox / f"{world['package']}.apworld")
    rec.update(package=world["package"], manifest_game=world["game"])
    rec["stages"]["install"] = {"status": "ok"}
    return rec


def container_stage(rec: dict, folder: Path, name: str) -> None:
    out = folder / "out"
    out.mkdir()
    out.chmod(0o777)  # the container's user isn't this one
    cmd = ["podman", "run", "--rm", "--name", name, "--network", "none", "--read-only",
           "--tmpfs", "/tmp:rw,size=768m", "--user", "1000:1000", "--memory", MEMORY, "--memory-swap", MEMORY,
           "--cpus", CPUS, "--pids-limit", PIDS, "--cap-drop", "all", "--security-opt", "no-new-privileges",
           "-v", f"{folder / 'in'}:/in:ro", "-v", f"{out}:/out:rw",
           IMAGE, f"/in/{rec['package']}.apworld", "/out"]
    log = out / "container.log"
    timed_out = False
    with open(log, "wb") as f:
        p = subprocess.Popen(cmd, stdout=f, stderr=subprocess.STDOUT)
        try:
            p.wait(SECONDS)
        except subprocess.TimeoutExpired:
            timed_out = True
            subprocess.run(["podman", "kill", name], capture_output=True)
            p.wait(60)
    try:
        result = json.loads((out / "result.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        result = {"stages": {}, "current": "load"}
    rec["stages"].update(result.get("stages", {}))
    for key in ("loaded_game", "options", "slot_data_keys"):
        if key in result:
            rec[key] = result[key]
    current = result.get("current")
    if current and current not in rec["stages"]:
        tail = log.read_bytes()[-2000:].decode("utf-8", "replace").strip().splitlines()
        rec["stages"][current] = {"status": "timed out" if timed_out else "failed",
                                  "error": f"container ended (exit {p.returncode})" + (f": {tail[-1]}" if tail else "")}


def check_one(release: dict, work: Path, n: int) -> dict:
    folder = work / f"{n:04d}"
    folder.mkdir()
    rec = host_stage(release, folder)
    if rec["stages"].get("install", {}).get("status") == "ok":
        container_stage(rec, folder, f"pallago-cc-{os.getpid()}-{n}")
    # Keep the per-game log out of the repository; it stays in the work folder until the run ends.
    return rec


def build_image() -> None:
    """The image: the pinned Python, Archipelago and Universal Tracker from helper/.dev, and the helper."""
    pins = dict(line.split("=", 1) for line in (REPO / "helper/pins.env").read_text().splitlines()
                if line.strip() and not line.startswith("#"))
    if not (AP_DIR / ".git").is_dir():
        raise SystemExit("helper/.dev is missing: run `mise run setup` first")
    head = subprocess.run(["git", "-C", str(AP_DIR), "rev-parse", "--short=7", "HEAD"], check=True,
                          capture_output=True, text=True).stdout.strip()
    if not pins["AP_COMMIT"].startswith(head[:7]):
        raise SystemExit(f"helper/.dev/Archipelago is at {head}, not the pinned {pins['AP_COMMIT']}")
    with tempfile.TemporaryDirectory(prefix="pallago-cc-image-") as ctx:
        ctx = Path(ctx)
        ap = ctx / "Archipelago"
        ap.mkdir()
        archive = subprocess.run(["git", "-C", str(AP_DIR), "archive", "HEAD"], check=True, capture_output=True).stdout
        subprocess.run(["tar", "-x", "-C", str(ap)], input=archive, check=True)
        shutil.copytree(AP_DIR / "worlds" / "tracker", ap / "worlds" / "tracker")
        shutil.copy(REPO / "helper" / ".dev" / "requirements.txt", ctx / "requirements.txt")
        shutil.copytree(REPO / "helper", ctx / "helper", ignore=shutil.ignore_patterns(".dev", "test_*", "__pycache__"))
        shutil.copytree(REPO / "games", ctx / "games")
        shutil.copy(HERE / "in_container.py", ctx / "in_container.py")
        subprocess.run(["podman", "build", "-t", IMAGE, "-f", str(HERE / "Containerfile"),
                        "--build-arg", f"PYTHON_VERSION={pins['PYTHON_VERSION']}",
                        "--build-arg", f"UV_VERSION={pins['UV_VERSION']}", str(ctx)], check=True)


def run(args) -> int:
    ap_version = archipelago_version(AP_DIR)
    status, index = http_get(INDEX_URL, INDEX_LIMIT)
    if status != 200:
        raise SystemExit(f"the community list: HTTP {status}")
    listed = releases(index, ap_version)
    if args.only:
        wanted = set(args.only.split(","))
        listed = [r for r in listed if r["id"] in wanted]
    if not args.no_build:
        build_image()
    # Under /private/tmp on macOS: the Podman machine shares /private, so the folders can be mounted.
    work = Path(tempfile.mkdtemp(prefix="pallago-cc-", dir=args.work))
    results = []
    started = time.time()
    try:
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            futures = {pool.submit(check_one, r, work, n): r for n, r in enumerate(listed)}
            for i, done in enumerate(concurrent.futures.as_completed(futures), 1):
                rec = done.result()
                results.append(rec)
                worst = next((f"{s}: {v['status']}" for s, v in rec["stages"].items() if v["status"] != "ok"), "ok")
                print(f"[{i}/{len(listed)}] {rec['id']}: {worst}", flush=True)
    finally:
        if args.keep:
            print(f"kept {work}")
        else:
            shutil.rmtree(work, ignore_errors=True)
    results.sort(key=lambda r: (r["game"].lower(), r["id"]))
    report = {"archipelago": ap_version, "index": INDEX_URL, "checked_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
              "seconds": round(time.time() - started), "worlds": results}
    Path(args.out).write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    print(f"wrote {args.out}")
    return 0


# ---------- The summary ----------

ALL_STAGES = ("download", "install") + STAGES


def summary(report: dict) -> str:
    worlds = report["worlds"]
    lines = [f"Archipelago {report['archipelago']}, {len(worlds)} worlds, checked {report['checked_at']}.", "",
             "| Stage | ok | failed | timed out | not reached | other |", "|---|---|---|---|---|---|"]
    for stage in ALL_STAGES:
        counts = {"ok": 0, "failed": 0, "timed out": 0}
        other = 0
        for w in worlds:
            s = w["stages"].get(stage, {}).get("status")
            if s in counts:
                counts[s] += 1
            elif s is not None:
                other += 1
        reached = sum(counts.values()) + other
        lines.append(f"| {stage} | {counts['ok']} | {counts['failed']} | {counts['timed out']} | "
                     f"{len(worlds) - reached} | {other} |")
    mism = [w for w in worlds if w.get("mismatch")]
    lines += ["", f"Files changed after they were listed: {len(mism)}"]
    for w in mism:
        used = w.get("version")
        lines.append(f"- {w['id']} {w['listed_version']}: " + (f"installed {used} instead" if used else "nothing installed"))
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="check.py")
    sub = parser.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--only", help="comma-separated world ids")
    r.add_argument("--jobs", type=int, default=2)
    r.add_argument("--work", default="/private/tmp" if sys.platform == "darwin" else None)
    r.add_argument("--out", default=os.path.join(tempfile.gettempdir(), "pallago-community-check.json"))
    r.add_argument("--keep", action="store_true", help="keep the work folder (downloads and logs)")
    r.add_argument("--no-build", action="store_true", help="reuse the image already built")
    s = sub.add_parser("report")
    s.add_argument("results")
    args = parser.parse_args(argv)
    if args.cmd == "run":
        return run(args)
    print(summary(json.loads(Path(args.results).read_text(encoding="utf-8"))), end="")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
