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
import warnings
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
        # A failed older download raises Refused: pallago stops there too, not knowing whether one would match.
        got = fetch_allowed(get, older["url"], older["size"], MAX_WORLD_SIZE)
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


# ---------- Imports: what a world needs from the runtime ----------

# Packages another change would remove from pallago's runtime, by import name ("google.protobuf" by its prefix).
WATCHED = ("portpicker", "aiohttp", "loguru", "google.protobuf", "nest_asyncio", "factorio_rcon", "psutil", "attr",
           "attrs", "multidict", "yarl", "frozenlist", "aiosignal", "propcache", "aiohappyeyeballs")


def _watched(name: str) -> str | None:
    return next((w for w in WATCHED if name == w or name.startswith(w + ".")), None)


def scan_imports(path: Path, package: str) -> dict[str, list[str]]:
    """Which WATCHED packages the world imports, read with ast (parsed, never run). "load": at module level in the
    package's __init__ or a module it imports at module level, as Archipelago does on load; "guarded": the same but
    inside a try; "elsewhere": anywhere else (inside functions, client or launcher modules)."""
    import ast
    sources: dict[str, ast.Module] = {}
    with zipfile.ZipFile(path) as z:
        for name in z.namelist():
            if name.startswith(package + "/") and name.endswith(".py"):
                try:
                    with warnings.catch_warnings():
                        warnings.simplefilter("ignore")  # the world's own invalid escapes and such
                        sources[name[len(package) + 1:-3].replace("/", ".")] = ast.parse(z.read(name))
                except (SyntaxError, ValueError, RecursionError, MemoryError):
                    pass
    found: dict[str, set] = {"load": set(), "guarded": set(), "elsewhere": set()}
    tops = {m.split(".")[0] for m in sources if m != "__init__"}

    def module_of(key: str, node) -> list[str]:
        """The package's own modules an import in module `key` names ("" is the package itself)."""
        if key == "__init__":
            here = []
        elif key.endswith(".__init__"):
            here = key[:-len(".__init__")].split(".")
        else:
            here = key.split(".")[:-1]
        def own(name: str) -> list[str] | None:
            parts = name.split(".")
            if parts[:2] == ["worlds", package]:
                return parts[2:]
            # A folder of its own put on sys.path (a vendored library) and imported by its plain name.
            return parts if parts[0] in tops else None

        if isinstance(node, ast.Import):
            return [".".join(t) for a in node.names if (t := own(a.name)) is not None]
        if node.level:
            if node.level - 1 > len(here):
                return []
            target = here[:len(here) - (node.level - 1)] + (node.module.split(".") if node.module else [])
        elif node.module and (t := own(node.module)) is not None:
            target = t
        else:
            return []
        prefix = ".".join(target)
        return [prefix] + [f"{prefix}.{a.name}".lstrip(".") for a in node.names]

    def walk(node, top: bool, guarded: bool, mod: str, follow: list):
        for child in ast.iter_child_nodes(node):
            if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef, ast.Lambda)):
                walk(child, False, guarded, mod, follow)
            elif isinstance(child, ast.Try):
                walk(child, top, True, mod, follow)
            elif isinstance(child, (ast.Import, ast.ImportFrom)):
                names = [a.name for a in child.names] if isinstance(child, ast.Import) else (
                    [child.module] + [f"{child.module}.{a.name}" for a in child.names] if child.module and not child.level else [])
                for n in names:
                    if w := _watched(n):
                        found["load" if top and not guarded else "guarded" if top else "elsewhere"].add(w)
                if top:
                    follow += module_of(mod, child)
            else:
                walk(child, top, guarded, mod, follow)

    loaded, queue = set(), ["__init__"]
    while queue:
        mod = queue.pop()
        key = "__init__" if mod == "" else mod if mod in sources else f"{mod}.__init__" if f"{mod}.__init__" in sources else None
        if key is None or key in loaded:
            continue
        loaded.add(key)
        follow: list[str] = []
        walk(sources[key], True, False, key, follow)
        queue += follow
    for mod, tree in sources.items():
        if mod not in loaded:
            walk(tree, False, False, mod, [])
    found["guarded"] -= found["load"]
    found["elsewhere"] -= found["load"] | found["guarded"]
    return {k: sorted(v) for k, v in found.items() if v}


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
    if imports := scan_imports(inbox / f"{world['package']}.apworld", world["package"]):
        rec["imports"] = imports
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
# Packages helper/dev.py leaves out of pallago's runtime (SKIPPED_REQUIREMENTS), by their import names.
SKIPPED_MODULES = ("kivy", "kivymd", "pyshortcuts", "pymem", "pymemoryeditor", "dolphin_memory_engine", "mpyq")
NETWORK = r"HTTPSConnectionPool|NameResolution|Network is unreachable|urlopen error|Temporary failure in name resolution"
# (stage or "", pattern in the first error line, class, why). The first match wins. Classes, as the brief has them:
# a: the world is broken, or needs what the sandbox can't have (a ROM, the game's files, the network, other players);
# b: incompatible with pallago's pinned Archipelago; c: pallago's own picking, install, helper or adapters.
RULES = [
    ("download", r"changed after it was listed", "a", "the file was changed after the list recorded it"),
    ("download", r"too big", "c", "over pallago's 64 MB limit (by design)"),
    ("download", r"", "a", "the download failed"),
    ("install", r"isn't a Python package name", "c", "pallago refuses a package name Archipelago loads"),
    ("install", r"", "a", "not an Archipelago world file"),
    ("load", r"already includes", "c", "listed, but pallago's Archipelago already includes the game"),
    ("load", r"isn't offered \(a hidden world\)", "a", "not a game: a tool or client for Archipelago"),
    ("load", r"didn't load this file", "a", "not a game: no world in the file"),
    ("load", r"No module named '(%s)'" % "|".join(SKIPPED_MODULES), "c",
     "needs a package pallago leaves out of its runtime"),
    ("", NETWORK, "a", "needs the network (none in the sandbox; pallago has it)"),
    ("load", r"minimum core version|maximum core version|cannot import name .* from '(BaseClasses|Options|"
             r"rule_builder|NetUtils|Utils|Fill|entrance_rando|worlds\.(AutoWorld|generic|Files|LauncherComponents))'|"
             r"Version\.__new__", "b",
     "written for another Archipelago version"),
    ("", r"No module named 'worlds\.|cannot import name .* from 'worlds\.", "a", "parts of its own code are missing"),
    ("", r"No module named", "a", "needs a Python package Archipelago doesn't ship"),
    ("", r"No such file or directory: '/tmp/user/data/", "c",
     "writes to Archipelago's data folder, which pallago's user folder lacks"),
    ("", r"codeforces\.api\.UnknownError", "a", "needs the network (none in the sandbox; pallago has it)"),
    ("", r"Choice option 'random' cannot be manually assigned|cannot be specified multiple times|bad magic number|"
         r"MultiWorld' object has no attribute|Use adjust_filler_items|could never be equal|get_options\(\) is "
         r"deprecated", "b",
     "written for another Archipelago version"),
    ("generate", r"pallago needs its ROM|rom_file|\.(sfc|smc|z64|n64|gba|gb|gbc|nes|iso|bin)\b|puz file", "a",
     "needs a ROM or the game's own files"),
    ("generate", r"meta-world|hint game|requires at least one other player|other worlds|must be generated from",
     "a", "can't generate alone (needs other games in the room, or another generator)"),
    ("generate", r"No more spots|Could not access required locations|already placed|already exists in the "
                 r"(location|entrance) cache|could not verify|FillError|not beatable|Not all items placed|"
                 r"No sphere 1|slain$", "a",
     "its own logic fails with default options"),
    ("generate", r"can't be played alone|at least one additional|other non-", "a",
     "can't generate alone (needs other games in the room, or another generator)"),
    ("", r"ValidationError|Duplicate item reference|does not appear to be in|generates more items|higher than maximum|"
         r"lower than minimum|Could not find option|type\[|argument of type 'int' is not iterable|Exception:\s*$|"
         r"No goal is selected|list is empty|Found unexpected key|PerGameCommonOptions' object has no attribute", "a",
     "its own data or default options are invalid"),
    ("", r"No such file or directory: '(Archipelago|output)/", "a", "expects to run from Archipelago's own folder layout"),
    ("", r"", "?", "not classified yet"),
]


def builtin_packages() -> set[str]:
    """The world folders pallago's Archipelago includes (a file with the same package name is never loaded)."""
    folder = AP_DIR / "worlds"
    return {p.name for p in folder.iterdir() if p.is_dir()} if folder.is_dir() else set()


def classify(world: dict, builtin: set[str] = frozenset()) -> tuple[str, str, str] | None:
    """(stage, class, why) for the first stage that didn't pass, or None when every stage passed. The tracker's
    "unavailable" counts as passing: pallago shows no tracker for every game without an adapter, by design."""
    if world.get("package") in builtin and world["stages"].get("load", {}).get("status") == "failed":
        return "load", "c", "listed, but pallago's Archipelago already includes the game"
    for stage in ALL_STAGES:
        s = world["stages"].get(stage)
        if s is None or s["status"] == "ok" or s["status"].startswith("unavailable"):
            continue
        if s["status"] == "timed out":
            return stage, "a", "timed out"
        if "container ended (exit 137)" in s.get("error", ""):
            return stage, "a", "needs more memory than the sandbox's limit"
        for where, pattern, cls, why in RULES:
            if where in ("", stage) and re.search(pattern, s.get("error", "")):
                return stage, cls, why
    return None


def _cell(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ")


def summary(report: dict) -> str:
    """The Markdown tables for docs/community-games-report.md."""
    worlds = report["worlds"]
    builtin = builtin_packages()
    classes = {w["id"]: classify(w, builtin) for w in worlds}
    passed = sum(1 for c in classes.values() if c is None)
    lines = [f"Archipelago {report['archipelago']}, {len(worlds)} worlds on the list, checked {report['checked_at']} "
             f"in {round(report['seconds'] / 60)} minutes. **{passed} passed every stage.**", "",
             "### Per stage", "",
             "| Stage | ok | failed | timed out | not reached |", "|---|---|---|---|---|"]
    for stage in ALL_STAGES:
        counts = {"ok": 0, "failed": 0, "timed out": 0}
        for w in worlds:
            st = w["stages"].get(stage, {}).get("status")
            if st is not None:
                counts["ok" if st.startswith("unavailable") else st] += 1
        reached = sum(counts.values())
        lines.append(f"| {stage} | {counts['ok']} | {counts['failed']} | {counts['timed out']} | {len(worlds) - reached} |")
    tracker = sum(1 for w in worlds if w["stages"].get("tracker", {}).get("status", "").startswith("unavailable"))
    lines += ["", f"The tracker stage counts as ok when pallago says why there's no tracker: {tracker} of them, all "
                  "`no_adapter` (pallago has adapters only for its own ROM games)." if tracker else "", "",
              "### Per class", "", "| Class | Why | Worlds |", "|---|---|---|"]
    count: dict = {}
    for c in classes.values():
        if c:
            count[c[1:]] = count.get(c[1:], 0) + 1
    for (cls, why), n in sorted(count.items(), key=lambda kv: (kv[0][0], -kv[1])):
        lines.append(f"| {cls} | {why} | {n} |")
    lines += ["", "### Worlds that don't load at all", "",
              "Failed at download, install or load, so pallago can't offer them as games.", "",
              "| Game | id | Version | Stage | Class | Why | Error |", "|---|---|---|---|---|---|---|"]
    for w in worlds:
        c = classes[w["id"]]
        if c and c[0] in ("download", "install", "load"):
            error = w["stages"][c[0]].get("error", "")
            lines.append(f"| {_cell(w['game'])} | {w['id']} | {w.get('version', w['listed_version'])} | {c[0]} | "
                         f"{c[1]} | {c[2]} | {_cell(error[:140])} |")
    lines += ["", "### Worlds that load but don't generate or serve", "",
              "| Game | id | Stage | Class | Why | Error |", "|---|---|---|---|---|---|"]
    for w in worlds:
        c = classes[w["id"]]
        if c and c[0] not in ("download", "install", "load"):
            error = w["stages"][c[0]].get("error", "")
            lines.append(f"| {_cell(w['game'])} | {w['id']} | {c[0]} | {c[1]} | {c[2]} | {_cell(error[:140])} |")
    mism = [w for w in worlds if w.get("mismatch")]
    lines += ["", "### Files changed after the list recorded them", "",
              f"{len(mism)} worlds' newest file no longer matches the list's size and SHA-256. pallago tries up to "
              f"{OLDER_TRIED} older versions, as `community::download` does.", ""]
    for w in mism:
        used = w.get("version")
        lines.append(f"- {w['id']} {w['listed_version']}: " + (f"installed {used} instead" if used else "no older version matches"))
    imports: dict = {}
    for w in worlds:
        for where, names in w.get("imports", {}).items():
            for name in names:
                imports.setdefault((name, where), []).append(w["id"])
    if imports:
        lines += ["", "### Imports of packages proposed for removal from the runtime", "",
                  "Read from the files with `ast`, not run. \"load\": at module level of the package or a module it "
                  "imports on load; \"elsewhere\": inside functions or client modules only.", "",
                  "| Package | Where | Worlds |", "|---|---|---|"]
        for (name, where), ids in sorted(imports.items()):
            lines.append(f"| {name} | {where} | {len(ids)}: {', '.join(sorted(ids))} |")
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
