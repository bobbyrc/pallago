"""Long-lived availability helper: newline-delimited JSON on stdin/stdout (see the wire format in the plan).

Archipelago is imported lazily so that nothing it prints reaches the real stdout, which __main__ redirects at the fd level first.
"""
import json
import logging
import os
import sys
import tempfile
import traceback
from typing import TextIO

import yaml

from adapters import ADAPTERS


class Unavailable(Exception):
    def __init__(self, reason: str, detail: str = ""):
        super().__init__(reason, detail)
        self.reason, self.detail = reason, detail


class Session:
    def __init__(self, game: str, slot: int, slot_name: str, team: int, slot_data: dict, locations: list[int]):
        from worlds.AutoWorld import AutoWorldRegister
        from worlds.tracker.TrackerCore import TrackerCore

        world_cls = AutoWorldRegister.world_types.get(game)
        if world_cls is None:
            raise Unavailable("unknown_game", game)
        if getattr(world_cls, "disable_ut", False):
            raise Unavailable("opted_out", game)
        adapter = ADAPTERS.get(game)
        if adapter is None:
            raise Unavailable("no_adapter", game)
        try:
            # Kept for the session's life: UT reads the yaml folder when it generates.
            self._dir = tempfile.TemporaryDirectory()
            with open(self._dir.name + "/p.yaml", "w") as f:
                yaml.safe_dump({"name": slot_name, "game": game, game: adapter(slot_data)}, f)
            core = TrackerCore(logging.getLogger("ut"), False, False)
            core.set_slot_params(game, slot, slot_name, team)
            core.player_folder_override = self._dir.name
            core.run_generator()
            core.initalize_tracker_core(world_cls, slot_data)  # sic
            if core.multiworld is None or core.player_id is None:
                lines = (getattr(core, "gen_error", None) or "").strip().splitlines()
                raise Unavailable("failed", lines[-1] if lines else "world build failed")
            core.set_missing_locations(set(locations))
        except Unavailable:
            raise
        except Exception:
            raise Unavailable("failed", traceback.format_exc().strip().splitlines()[-1])
        self.core = core

    def available(self, items: list[list[int]]) -> list[int]:
        from NetUtils import NetworkItem

        try:
            self.core.set_items_received([NetworkItem(*i) for i in items])
            self.core.updateTracker()
            return sorted(self.core.locations_available)
        except Exception:
            raise Unavailable("failed", traceback.format_exc().strip().splitlines()[-1])


def serve(stdin: TextIO, out: TextIO) -> None:
    def reply(obj: dict) -> None:
        out.write(json.dumps(obj) + "\n")
        out.flush()

    def unavailable(e: Unavailable) -> None:
        reply({"event": "unavailable", "reason": e.reason, "detail": e.detail})

    session = None
    for line in stdin:
        try:
            msg = json.loads(line)
            cmd = msg["cmd"]
        except (ValueError, KeyError, TypeError):
            print(f"ignoring unparseable line: {line.strip()[:200]}", file=sys.stderr)
            continue
        if cmd == "start":
            session = None
            try:
                session = Session(msg["game"], msg["slot"], msg["slot_name"], msg["team"], msg["slot_data"],
                                  msg["locations"])
            except Unavailable as e:
                unavailable(e)
            except KeyError as e:
                unavailable(Unavailable("failed", f"start missing field {e.args[0]}"))
        elif cmd == "items":
            if session is None:
                continue
            if "items" not in msg:
                print("items missing field 'items'", file=sys.stderr)
                continue
            try:
                reply({"event": "available", "locations": session.available(msg["items"])})
            except Unavailable as e:
                session = None
                unavailable(e)
        else:
            print(f"ignoring unknown cmd: {cmd!r}", file=sys.stderr)


if __name__ == "__main__":
    # Keep fd 1 for the protocol only: C extensions and child processes write to fd 1 directly.
    # Windows would write \r\n and use the ANSI code page; the wire is UTF-8 with \n.
    sys.stdin.reconfigure(encoding="utf-8")
    out = os.fdopen(os.dup(1), "w", encoding="utf-8", newline="\n")
    os.dup2(2, 1)
    sys.stdout = sys.stderr
    if user_dir := os.environ.get("PALLAGO_AP_USER_DIR"):
        # Archipelago caches these paths on first use, so set them before anything else reads them.
        os.makedirs(user_dir + "/Players", exist_ok=True)
        import Utils
        Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir
    serve(sys.stdin, out)
