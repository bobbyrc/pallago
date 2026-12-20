"""Runs inside the check's container (no network, read-only image): one world through what pallago does with it.

  in_container.py WORLD.apworld OUT_DIR

Writes OUT_DIR/result.json after every stage: {"current": stage, "stages": {stage: {"status", "error"?, ...}}}, so
a world that hangs or kills the process still leaves the stages it passed. Stages, in pallago's order:
  load      the world is installed into a fresh worlds folder and Archipelago loads it (catalog.py games)
  options   the game's options, as the Library shows them (catalog.py options), and as JSON
  settings  a player file with every option at its default (catalog.py write)
  inspect   the hosting screen reads that file (host.py inspect)
  generate  a one-player game (host.py generate)
  serve     host.py serve runs it; a client does pallago's handshake (ap_client.rs) and gets Connected
  tracker   the availability helper's start with that slot_data (availability_helper.Session)
"""
import asyncio
import json
import os
import shutil
import subprocess
import sys
import tempfile
import traceback

HELPER = "/opt/pallago/helper"
NAME = "Player1"


def error_line(text: str) -> str:
    """An error's own line: the last of a traceback or of a message."""
    lines = [ln.strip() for ln in str(text).strip().splitlines() if ln.strip()]
    return lines[-1][:500] if lines else "(no message)"


class Stage(Exception):
    """A stage's own failure, with the line to report."""


async def handshake(port: int, game: str) -> dict:
    """What ap_client.rs sends: GetDataPackage after RoomInfo, Connect (tags Tracker, game "") after DataPackage."""
    import websockets
    async with websockets.connect(f"ws://127.0.0.1:{port}", max_size=None, open_timeout=30) as ws:
        while True:
            for packet in json.loads(await asyncio.wait_for(ws.recv(), 60)):
                cmd = packet.get("cmd")
                if cmd == "RoomInfo":
                    await ws.send(json.dumps([{"cmd": "GetDataPackage", "games": packet.get("games", [])}]))
                elif cmd == "DataPackage":
                    games = packet["data"]["games"]
                    if game not in games:
                        raise Stage(f"the data package has no {game}")
                    await ws.send(json.dumps([{
                        "cmd": "Connect", "game": "", "name": NAME, "password": None, "uuid": "community-check",
                        "tags": ["Tracker"], "items_handling": 7, "slot_data": True,
                        "version": {"major": 0, "minor": 6, "build": 9, "class": "Version"}}]))
                elif cmd == "ConnectionRefused":
                    raise Stage(f"connection refused: {packet.get('errors')}")
                elif cmd == "Connected":
                    return packet


def main(world: str, out: str) -> None:
    result = {"current": None, "stages": {}}

    def save():
        with open(os.path.join(out, "result.json.tmp"), "w", encoding="utf-8") as f:
            json.dump(result, f)
        os.replace(os.path.join(out, "result.json.tmp"), os.path.join(out, "result.json"))

    def start(stage):
        result["current"] = stage
        save()

    def ok(stage, **extra):
        result["stages"][stage] = {"status": "ok", **extra}
        save()

    def fail(stage, error, status="failed"):
        result["stages"][stage] = {"status": status, "error": error_line(error)}
        save()

    user = os.environ["PALLAGO_AP_USER_DIR"]
    os.makedirs(os.environ["HOME"], exist_ok=True)
    os.makedirs(user + "/Players", exist_ok=True)
    os.makedirs(user + "/worlds", exist_ok=True)
    shutil.copy(world, os.path.join(user, "worlds", os.path.basename(world)))  # community::install
    os.chdir(user)  # the installed app runs every helper in its user folder (helper.rs)
    import Utils
    Utils.user_path.cached_path = Utils.home_path.cached_path = user  # as every helper's __main__ does
    sys.path.insert(0, HELPER)

    stage = "load"
    try:
        start(stage)
        import catalog
        listing = catalog.list_games()
        json.dumps(listing)
        mine = [w for w in listing["installed"] if w["file"] == os.path.basename(world)]
        if not mine:
            raise Stage("catalog.py games doesn't list the file")
        if mine[0]["error"]:
            raise Stage(mine[0]["error"])
        game = mine[0]["game"]
        if game not in listing["games"]:
            raise Stage(f"{game} loaded but isn't offered (a hidden world)")
        result["loaded_game"] = game
        ok(stage, world_version=listing["world_versions"].get(game))

        stage = "options"
        start(stage)
        options = catalog.game_options(game)
        json.dumps(options)
        if "error" in options:
            raise Stage(options["error"])
        result["options"] = sum(len(g["options"]) for g in options["groups"])
        ok(stage)

        stage = "settings"
        start(stage)
        written = catalog.write({"game": game, "name": NAME, "options": {}})
        if "error" in written:
            raise Stage(written["error"])
        players = tempfile.mkdtemp()
        yaml_path = os.path.join(players, f"{NAME}.yaml")
        with open(yaml_path, "w", encoding="utf-8") as f:
            f.write(written["yaml"])
        ok(stage)

        stage = "inspect"
        start(stage)
        import host
        seen = host.inspect([yaml_path], host.known_games())
        json.dumps(seen)
        if seen["problems"]:
            raise Stage(seen["problems"][0]["message"])
        if [p["game"] for p in seen["players"]] != [game]:
            raise Stage(f"read the players as {seen['players']}")
        ok(stage)

        stage = "generate"
        start(stage)
        try:
            zip_path = host.generate([yaml_path], tempfile.mkdtemp(), lambda e: None)
        except host.HostError as e:
            raise Stage(e.message)
        ok(stage)

        stage = "serve"
        start(stage)
        port = host.free_port("127.0.0.1", 38281)
        server = subprocess.Popen([sys.executable, os.path.join(HELPER, "host.py"), "serve", zip_path,
                                   "--host", "127.0.0.1", "--port", str(port)],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        try:
            event = json.loads(server.stdout.readline() or "{}")
            if event.get("event") != "serving":
                raise Stage(event.get("message") or f"host.py serve ended: {event}")
            connected = asyncio.run(handshake(event["port"], game))
        finally:
            server.stdin.close()
            try:
                server.wait(30)
            except subprocess.TimeoutExpired:
                server.kill()
        slot_data = connected.get("slot_data") or {}
        result["slot_data_keys"] = len(slot_data)
        ok(stage)

        stage = "tracker"
        start(stage)
        from availability_helper import Session, Unavailable
        missing = connected.get("missing_locations", [])
        try:
            session = Session(game, connected["slot"], NAME, connected["team"], slot_data, missing)
            available = session.available([])
            ok(stage, available=len(available), missing=len(missing))
        except Unavailable as e:
            # pallago shows "no tracker" for this reason; "failed" is a crash inside Universal Tracker.
            fail(stage, f"{e.reason}: {e.detail}", "failed" if e.reason == "failed" else f"unavailable: {e.reason}")
    except Stage as e:
        fail(stage, str(e))
    except BaseException as e:  # noqa: B036 - a world's SystemExit counts as its failure too
        fail(stage, "".join(traceback.format_exception_only(e)))
        traceback.print_exc()
    result["current"] = None
    save()


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
    sys.stdout.flush()
    os._exit(0)  # a world's leftover threads must not keep the container alive
