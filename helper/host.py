"""Hosting helper: read player files, generate a game, hand it to archipelago.gg or serve it from this Mac.

Usage (one command per run; every line on stdout is one JSON object, the last one says how it ended):

  host.py inspect FILE...
      {"event": "players", "players": [{"file", "name", "game", "needs_rom"?}], "problems": [{"file", "message", "game"?}]}
      needs_rom (only ever true) means the player's game can't be shuffled here without its base ROM.
  host.py generate --out DIR [--rom GAME PATH]... FILE...
      {"event": "progress", "message"}*  then  {"event": "generated", "path": "DIR/AP_....zip"}
  host.py upload ZIP [--site https://archipelago.gg]
      {"event": "progress", "message"}*  then  {"event": "room", "url": ".../room/<id>", "address": "host:port"}
  host.py serve ZIP [--host 127.0.0.1] [--port 38281] [--password P]
      {"event": "serving", "port", "addresses": [LAN IPv4s]}, then runs until stdin closes or SIGTERM.

Any command can end with {"event": "error", "message": plain words, "player": name or null}.
Archipelago is imported lazily so that nothing it prints reaches the real stdout (see __main__).
"""
import argparse
import functools
import http.cookiejar
import json
import logging
import os
import re
import shutil
import signal
import socket
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.parse
import urllib.request
import uuid
from typing import Callable, TextIO

import yaml

Emit = Callable[[dict], None]


class HostError(Exception):
    def __init__(self, message: str, player: str | None = None):
        super().__init__(message)
        self.message, self.player = message, player


# --- reading player files ---

def read_players(path: str) -> list[tuple[str, str]]:
    """(name, game) for each player in one file; raises HostError with plain words."""
    label = os.path.basename(path)
    try:
        with open(path, encoding="utf-8-sig") as f:
            docs = [d for d in yaml.safe_load_all(f) if d is not None]
    except (OSError, UnicodeDecodeError, yaml.YAMLError):
        raise HostError(f"{label} isn't a player file pallago can read.")
    if not docs:
        raise HostError(f"{label} is empty.")
    players = []
    for doc in docs:
        if not isinstance(doc, dict) or "name" not in doc or "game" not in doc:
            raise HostError(f"{label} isn't a player file: it has no player name or game.")
        game = doc["game"]
        if isinstance(game, dict):  # weighted choice: the generator picks one; show it only when there is one
            choices = [g for g, w in game.items() if w]
            game = choices[0] if len(choices) == 1 else "Random game"
        players.append((str(doc["name"]), str(game)))
    return players


def known_games() -> set[str]:
    from worlds.AutoWorld import AutoWorldRegister
    return set(AutoWorldRegister.world_types)


def rom_required(game: str, timeout: float = 10) -> bool:
    """rom-warning: whether game's world refuses to shuffle without its base ROM. A dry run of the world's own
    pre-shuffle check (the step that fails at Shuffle) with its rom_file pointed at a path that doesn't exist,
    so no ROM is read. True only when the check names that path; a pass, any other failure (Final Fantasy's
    check needs the real player options) or a check slower than timeout means False."""
    import play
    import settings
    from worlds.AutoWorld import AutoWorldRegister
    world = AutoWorldRegister.world_types.get(game)
    group = getattr(settings.get_settings(), world.settings_key, None) if world else None
    if group is None or not hasattr(type(group), "rom_file"):
        return False
    missing = os.path.join(tempfile.gettempdir(), f"pallago-no-rom-{uuid.uuid4().hex}", "rom")

    def check() -> bool:
        settings.no_gui = True  # a missing ROM raises instead of opening a file dialog
        override = play.set_rom_file(group, missing)
        try:
            return dry_run(world, missing)
        finally:
            play.restore_rom_file(*override)

    return bounded(check, timeout) is True


def dry_run(world, missing: str) -> bool:
    """Whether world's pre-shuffle check fails for want of the file at missing: an OSError for that path anywhere
    in the exception's chain, else its message naming the path as is or repr()-escaped (Windows doubles the
    backslashes)."""
    try:
        world.stage_assert_generate(None)
    except Exception as error:
        seen, e = set(), error
        while e is not None and id(e) not in seen:
            seen.add(id(e))
            if isinstance(e, OSError) and missing in (e.filename, e.filename2):
                return True
            e = e.__cause__ or e.__context__
        text = "".join(traceback.format_exception_only(error))
        return missing in text or repr(missing)[1:-1] in text
    return False


def bounded(fn: Callable[[], object], timeout: float) -> object:
    """fn() run on a daemon thread; None if it raises or takes longer than timeout, which it is left to finish."""
    result = []

    def run():
        try:
            result.append(fn())
        except Exception:
            logging.error(traceback.format_exc())

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    thread.join(timeout)
    return result[0] if result else None


def inspect(files: list[str], games: set[str], rom_check: Callable[[str], bool] = lambda _: False) -> dict:
    players, problems = [], []
    for path in files:
        try:
            found = read_players(path)
            for name, game in found:
                if game != "Random game" and game not in games:
                    err = HostError(f"{os.path.basename(path)} is for {game}, a game pallago doesn't have.", name)
                    err.game = game  # friends: the friends path names the game the player would have to add
                    raise err
        except HostError as e:
            problem = {"file": path, "message": e.message}
            if getattr(e, "game", None) is not None:
                problem["game"] = e.game
            problems.append(problem)
            continue
        players += [{"file": path, "name": name, "game": game} for name, game in found]
    for player in players:
        try:
            if player["game"] != "Random game" and rom_check(player["game"]):
                player["needs_rom"] = True
        except Exception:  # rom-warning: a dry run that fails says nothing
            logging.error(traceback.format_exc())
    return {"event": "players", "players": players, "problems": problems}


# --- generating ---

NEEDS_ROM = "To shuffle {what}, pallago needs its ROM on this computer. Add the folder with the ROM, then try again."


def needs_rom(text: str, players: list[tuple[str, str]]) -> HostError | None:
    """snes-sni: the plain error when a world asked for a base ROM pallago doesn't have (settings raise
    "<Group>.rom_file is required" under no_gui), naming the player when there are several."""
    import settings
    from worlds.AutoWorld import AutoWorldRegister
    for game in dict.fromkeys(g for _, g in players):
        world = AutoWorldRegister.world_types.get(game)
        group = getattr(settings.get_settings(), world.settings_key, None) if world else None
        if group is None or f"{type(group).__name__}.rom_file is required" not in text:
            continue
        owners = [n for n, g in players if g == game]
        what = game if len(players) == 1 else f"{' and '.join(owners)}'s {game}"
        return HostError(NEEDS_ROM.format(what=what), owners[0])
    return None


def generate(files: list[str], out: str, emit: Emit, roms: dict[str, str] | None = None) -> str:
    """Generates into out (made fresh) and returns the multiworld .zip path. roms maps a game to the
    base ROM pallago found for it, for worlds that read theirs while generating."""
    players = []
    for path in files:
        players += read_players(path)
    names = [name for name, _ in players]
    for name in names:
        if [n.lower() for n in names].count(name.lower()) > 1:
            raise HostError(f"Two players are called {name}. Each player needs their own name.", name)
    players_dir = os.path.join(out, "players")
    os.makedirs(players_dir, exist_ok=True)
    for i, path in enumerate(files):
        shutil.copy(path, os.path.join(players_dir, f"{i:02d}-{os.path.basename(path)}"))
    emit({"event": "progress", "message": "Creating the game…"})
    import Generate
    import Main
    import settings
    import play
    # snes-sni: a world missing its base ROM raises instead of opening Archipelago's file dialog.
    settings.no_gui = True
    args = Generate.mystery_argparse([])  # defaults, then point it at our folders
    args.player_files_path, args.outputpath = players_dir, out
    args.weights_file_path, args.meta_file_path = "", ""
    overrides = []
    try:
        # snes-sni: each player's world reads the ROM pallago found, through its own rom_file setting.
        for game in dict.fromkeys(g for _, g in players):
            if game in (roms or {}):
                overrides.append(play.use_rom_file(game, roms[game]))
        erargs, seed = Generate.main(args)
        Main.main(erargs, seed)
    except Exception as e:
        logging.error(traceback.format_exc())
        text = "".join(traceback.format_exception_only(e)).strip()
        if missing := needs_rom(text, players):
            raise missing
        player = next((n for n in names if re.search(rf"\b{re.escape(n)}\b", text)), None)
        raise HostError(f"Couldn't create the game: {plain_error(text)}", player)
    finally:
        for group, previous in overrides:
            play.restore_rom_file(group, previous)
    zips = [f for f in os.listdir(out) if f.startswith("AP_") and f.endswith(".zip")]
    if not zips:
        raise HostError("Couldn't create the game: the generator made no game file.")
    return os.path.join(out, zips[0])


def plain_error(text: str) -> str:
    """The line of a generator error that says what is wrong, without exception names or log advice."""
    skip = re.compile(r"^(\w+(\.\w+)*: )?(Encountered \d+ error|See logs|\d+\. File |Which caused|Please fix)")
    lines = [ln.strip() for ln in text.splitlines() if ln.strip() and not skip.match(ln.strip())]
    line = lines[0] if lines else text.strip().splitlines()[-1]
    return re.sub(r"^\w+(\.\w+)*(Error|Exception): ", "", line).strip("'\"")


# --- archipelago.gg ---

def _multipart(field: str, path: str) -> tuple[bytes, str]:
    boundary = uuid.uuid4().hex
    with open(path, "rb") as f:
        data = f.read()
    name = os.path.basename(path).replace('"', "")
    body = (f"--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n"
            f"Content-Type: application/zip\r\n\r\n").encode() + data + f"\r\n--{boundary}--\r\n".encode()
    return body, f"multipart/form-data; boundary={boundary}"


def _flash_message(html: str) -> str | None:
    """The site reports upload problems as a flashed message on the same page."""
    m = re.search(r'class="user-message"[^>]*>(.*?)</div>', html, re.S)
    if not m:
        return None
    return re.sub(r"<[^>]+>", "", m.group(1)).strip() or None


def upload(zip_path: str, site: str, emit: Emit, wait: float = 60, poll: float = 1,
           sleep: Callable[[float], None] = time.sleep) -> dict:
    """Uploads a generated game, opens a room for it, and waits for the room's port.

    Mirrors what a person does in a browser: POST /uploads -> /seed/<id>, GET /new_room/<id> -> /room/<id>,
    then /api/room_status/<id> until the site has started the room and assigned last_port.
    """
    site = site.rstrip("/")
    opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
    opener.addheaders = [("User-Agent", "Pallago")]

    def fetch(url: str, data: bytes | None = None, content_type: str | None = None):
        req = urllib.request.Request(url, data=data)
        if content_type:
            req.add_header("Content-Type", content_type)
        try:
            with opener.open(req, timeout=120) as r:
                return r.geturl(), r.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as e:
            raise HostError(f"archipelago.gg answered with an error (HTTP {e.code}). Try again in a minute.")
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            raise HostError(f"Couldn't reach {urllib.parse.urlsplit(site).hostname}. Check your internet connection. ({e})")

    emit({"event": "progress", "message": "Sending the game to archipelago.gg…"})
    body, ctype = _multipart("file", zip_path)
    url, html = fetch(site + "/uploads", body, ctype)
    m = re.search(r"/seed/([A-Za-z0-9_-]+)$", urllib.parse.urlsplit(url).path)
    if not m:
        reason = _flash_message(html)
        raise HostError("archipelago.gg didn't accept the game" + (f": {reason}" if reason else "."))
    emit({"event": "progress", "message": "Opening a room…"})
    url, _ = fetch(f"{site}/new_room/{m.group(1)}")
    m = re.search(r"/room/([A-Za-z0-9_-]+)$", urllib.parse.urlsplit(url).path)
    if not m:
        raise HostError("archipelago.gg didn't open a room for the game.")
    room = m.group(1)
    emit({"event": "progress", "message": "Waiting for the room to start…"})
    deadline = time.monotonic() + wait
    while True:
        try:  # the room exists now: a bad poll is worth another try, not the end
            _, text = fetch(f"{site}/api/room_status/{room}")
            port = json.loads(text).get("last_port")
        except (HostError, ValueError, AttributeError):
            port = None
        if port and port > 0:
            host = urllib.parse.urlsplit(site).hostname
            return {"event": "room", "url": f"{site}/room/{room}", "address": f"{host}:{port}"}
        if time.monotonic() >= deadline:
            raise HostError(f"archipelago.gg made the room but it didn't start in time. Open {site}/room/{room} to start it.")
        sleep(poll)


# --- this Mac ---

def lan_addresses() -> list[str]:
    """This Mac's address on the local network; a UDP connect sends nothing, it only picks a route."""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.connect(("192.0.2.1", 9))
            ip = s.getsockname()[0]
        return [] if ip.startswith("127.") else [ip]
    except OSError:
        return []


def free_port(host: str, preferred: int) -> int:
    for port in (preferred, 0):
        with socket.socket() as s:
            try:
                s.bind((host, port))
            except OSError:
                continue
            return s.getsockname()[1]
    raise HostError("No free network port to host on.")


def serve(zip_path: str, host: str, port: int, password: str | None, emit: Emit, watch: TextIO) -> None:
    """Runs Archipelago's server in this process until `watch` closes or SIGTERM arrives."""
    import asyncio
    import MultiServer
    port = free_port(host, port)
    sys.argv = ["MultiServer.py", zip_path, "--host", host, "--port", str(port)]
    if password:
        sys.argv += ["--password", password]
    args = MultiServer.parse_args()
    # The server's own console reads sys.stdin; it gets nothing, and the real stdin only signals stop.
    sys.stdin = open(os.devnull)

    def announce():
        probe = "127.0.0.1" if host in ("0.0.0.0", "") else host
        for _ in range(600):
            try:
                with socket.create_connection((probe, port), timeout=1):
                    emit({"event": "serving", "port": port, "addresses": lan_addresses()})
                    return
            except OSError:
                time.sleep(0.1)

    def stop_when_closed():
        watch.read()
        signal.raise_signal(signal.SIGTERM)  # runs the server's own handler, which saves and exits; os.kill would hard-kill on Windows

    threading.Thread(target=announce, daemon=True).start()
    threading.Thread(target=stop_when_closed, daemon=True).start()
    try:
        asyncio.run(MultiServer.main(args))
    except asyncio.CancelledError:
        pass
    except Exception as e:
        raise HostError(f"Couldn't start the game on this Mac: {e}")


def main(argv: list[str], out: TextIO, watch: TextIO) -> int:
    def emit(obj: dict) -> None:
        out.write(json.dumps(obj) + "\n")
        out.flush()

    parser = argparse.ArgumentParser(prog="host.py")
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("inspect").add_argument("files", nargs="+")
    g = sub.add_parser("generate")
    g.add_argument("--out", required=True)
    # snes-sni: --rom GAME PATH, once per game whose world reads its base ROM while generating.
    g.add_argument("--rom", nargs=2, action="append", default=[], metavar=("GAME", "PATH"))
    g.add_argument("files", nargs="+")
    u = sub.add_parser("upload")
    u.add_argument("zip")
    u.add_argument("--site", default="https://archipelago.gg")
    s = sub.add_parser("serve")
    s.add_argument("zip")
    s.add_argument("--host", default="127.0.0.1")  # the app passes 0.0.0.0 only for "On this Mac"
    s.add_argument("--port", type=int, default=38281)
    s.add_argument("--password")
    args = parser.parse_args(argv)
    try:
        if args.cmd == "inspect":
            emit(inspect(args.files, known_games(), functools.cache(rom_required)))
        elif args.cmd == "generate":
            emit({"event": "generated", "path": generate(args.files, args.out, emit, dict(args.rom))})
        elif args.cmd == "upload":
            emit(upload(args.zip, args.site, emit))
        elif args.cmd == "serve":
            serve(args.zip, args.host, args.port, args.password, emit, watch)
        return 0
    except HostError as e:
        emit({"event": "error", "message": e.message, "player": e.player})
        return 1
    except Exception as e:
        logging.error(traceback.format_exc())
        emit({"event": "error", "message": f"Something went wrong: {e}", "player": None})
        return 1


if __name__ == "__main__":
    # Keep fd 1 for the protocol only: C extensions and child processes write to fd 1 directly.
    # Windows would write \r\n and use the ANSI code page; the wire is UTF-8 with \n.
    real_out = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    sys.stdin.reconfigure(encoding="utf-8")
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    logging.basicConfig(stream=sys.stderr, level=logging.INFO)
    if user_dir := os.environ.get("PALLAGO_AP_USER_DIR"):
        # Archipelago caches these paths on first use, so set them before anything else reads them.
        os.makedirs(user_dir + "/Players", exist_ok=True)
        import Utils
        Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir
    sys.exit(main(sys.argv[1:], real_out, sys.stdin))
