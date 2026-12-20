import errno
import hashlib
import http.server
import io
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import zipfile
from concurrent.futures import ThreadPoolExecutor

import host

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "fixtures", "archipelago_gg")


def player_file(directory: str, filename: str, text: str) -> str:
    path = os.path.join(directory, filename)
    with open(path, "w") as f:
        f.write(text)
    return path


def emerald(directory: str, name: str) -> str:
    return player_file(directory, f"{name}.yaml", f"name: {name}\ngame: Pokemon Emerald\nPokemon Emerald: {{}}\n")


class InspectTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)

    def test_lists_players_and_names_bad_files(self):
        good = emerald(self.dir.name, "Ash")
        bad = player_file(self.dir.name, "bad.yaml", "name: [oops\n")
        unknown = player_file(self.dir.name, "brock.yaml", "name: Brock\ngame: Not A Game\n")
        empty = player_file(self.dir.name, "notes.yaml", "just: words\n")
        result = host.inspect([good, bad, unknown, empty], {"Pokemon Emerald"})
        self.assertEqual(result["players"], [{"file": good, "name": "Ash", "game": "Pokemon Emerald"}])
        self.assertEqual([p["file"] for p in result["problems"]], [bad, unknown, empty])
        self.assertIn("bad.yaml", result["problems"][0]["message"])
        self.assertIn("Not A Game", result["problems"][1]["message"])
        self.assertEqual(result["problems"][1]["game"], "Not A Game")
        self.assertNotIn("game", result["problems"][0])
        self.assertNotIn("game", result["problems"][2])

    def test_several_players_in_one_file_and_weighted_games(self):
        path = player_file(self.dir.name, "two.yaml",
                           "name: A\ngame: Pokemon Emerald\n---\nname: B\ngame: {Pokemon Emerald: 1, Other: 1}\n")
        result = host.inspect([path], {"Pokemon Emerald"})
        self.assertEqual([(p["name"], p["game"]) for p in result["players"]], [("A", "Pokemon Emerald"), ("B", "Random game")])


    def test_marks_players_whose_game_needs_a_rom_to_shuffle(self):
        mario = one_player(self.dir.name, "Mario", "Super Mario World")
        ash = emerald(self.dir.name, "Ash")
        random = player_file(self.dir.name, "r.yaml", "name: R\ngame: {Super Mario World: 1, Pokemon Emerald: 1}\n")
        asked = []
        result = host.inspect([mario, ash, random], {"Super Mario World", "Pokemon Emerald"},
                              lambda game: asked.append(game) or game == "Super Mario World")
        self.assertEqual([p.get("needs_rom") for p in result["players"]], [True, None, None])
        self.assertNotIn("Random game", asked)

    def test_a_failing_rom_check_marks_nothing(self):
        def broken(game):
            raise RuntimeError("no settings")
        result = host.inspect([emerald(self.dir.name, "Ash")], {"Pokemon Emerald"}, broken)
        self.assertEqual(result["players"][0].get("needs_rom"), None)

    def test_a_rom_check_naming_the_missing_path_counts_on_windows_too(self):
        missing = "C:\\Users\\Ash\\AppData\\Local\\Temp\\pallago-no-rom-1\\rom"

        def world(error):
            class World:
                @classmethod
                def stage_assert_generate(cls, _):
                    raise error
            return World

        class Wrapping:  # a world that catches the OSError and raises its own, without naming the path
            @classmethod
            def stage_assert_generate(cls, _):
                try:
                    open(missing, "rb")
                except OSError:
                    raise RuntimeError("Couldn't read the base ROM")

        self.assertTrue(host.dry_run(world(FileNotFoundError(errno.ENOENT, "No such file", missing)), missing))
        self.assertTrue(host.dry_run(Wrapping, missing))
        self.assertTrue(host.dry_run(world(FileNotFoundError(repr(missing))), missing))
        self.assertTrue(host.dry_run(world(FileNotFoundError(missing)), missing))
        self.assertFalse(host.dry_run(world(FileNotFoundError(errno.ENOENT, "No such file", "C:\\other")), missing))
        self.assertFalse(host.dry_run(world(AttributeError("no options")), missing))

    def test_bounded_gives_up_on_a_slow_or_failing_check(self):
        self.assertEqual(host.bounded(lambda: True, 5), True)
        self.assertIsNone(host.bounded(lambda: time.sleep(2) or True, 0.05))
        self.assertIsNone(host.bounded(lambda: 1 / 0, 5))


class GenerateTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.events = []

    def test_generates_from_two_emerald_files(self):
        files = [emerald(self.dir.name, "Ash"), emerald(self.dir.name, "Misty")]
        path = host.generate(files, os.path.join(self.dir.name, "out"), self.events.append)
        self.assertTrue(path.endswith(".zip") and os.path.dirname(path) == os.path.join(self.dir.name, "out"))
        with zipfile.ZipFile(path) as z:
            self.assertTrue(any(n.endswith(".archipelago") for n in z.namelist()))
        self.assertEqual(self.events[0]["event"], "progress")

    def test_bad_option_names_the_player(self):
        files = [emerald(self.dir.name, "Ash"),
                 player_file(self.dir.name, "gary.yaml", "name: Gary\ngame: Pokemon Emerald\nPokemon Emerald:\n  goal: nonsense\n")]
        with self.assertRaises(host.HostError) as caught:
            host.generate(files, os.path.join(self.dir.name, "out"), self.events.append)
        self.assertEqual(caught.exception.player, "Gary")
        self.assertIn("nonsense", caught.exception.message)
        self.assertNotIn("Error:", caught.exception.message)

    def test_unreadable_file_is_named(self):
        files = [emerald(self.dir.name, "Ash"), player_file(self.dir.name, "bad.yaml", "name: [oops\n")]
        with self.assertRaises(host.HostError) as caught:
            host.generate(files, os.path.join(self.dir.name, "out"), self.events.append)
        self.assertIn("bad.yaml", caught.exception.message)

    def test_duplicate_names_are_named(self):
        files = [emerald(self.dir.name, "Ash"), player_file(self.dir.name, "ash2.yaml", "name: ash\ngame: Pokemon Emerald\n")]
        with self.assertRaises(host.HostError) as caught:
            host.generate(files, os.path.join(self.dir.name, "out"), self.events.append)
        self.assertEqual(caught.exception.player, "Ash")


def fixture(name: str) -> bytes:
    with open(os.path.join(FIXTURES, name), "rb") as f:
        return f.read()


class FakeSite(http.server.ThreadingHTTPServer):
    """archipelago.gg's upload flow, answered from recorded fixtures."""

    def __init__(self, accept: bool = True, starting_polls: int = 1, failing_polls: int = 0):
        self.accept, self.starting_polls, self.failing_polls = accept, starting_polls, failing_polls
        self.requests: list[tuple[str, str, str | None]] = []  # method, path, cookie
        self.upload: bytes = b""
        super().__init__(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.serve_forever, daemon=True).start()

    @property
    def url(self) -> str:
        return f"http://127.0.0.1:{self.server_address[1]}"


class Handler(http.server.BaseHTTPRequestHandler):
    server: FakeSite

    def log_message(self, *args):
        pass

    def reply(self, status: int, body: bytes = b"", location: str | None = None, ctype: str = "text/html"):
        self.send_response(status)
        if location:
            self.send_header("Location", location)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Set-Cookie", "session=abc; Path=/")
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        self.server.requests.append(("POST", self.path, self.headers.get("Cookie")))
        self.server.upload = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path != "/uploads":
            self.reply(404)
        elif self.server.accept:
            self.reply(302, location="/seed/SeedId1")
        else:
            self.reply(200, fixture("uploads-rejected.html"))

    def do_GET(self):
        self.server.requests.append(("GET", self.path, self.headers.get("Cookie")))
        if self.path == "/seed/SeedId1":
            self.reply(200, b"<html>seed</html>")
        elif self.path == "/new_room/SeedId1":
            self.reply(302, location="/room/RoomId1")
        elif self.path == "/room/RoomId1":
            self.reply(200, b"<html>room</html>")
        elif self.path == "/api/room_status/RoomId1" and self.server.failing_polls > 0:
            self.server.failing_polls -= 1
            self.reply(502)
        elif self.path == "/api/room_status/RoomId1":
            starting = self.server.starting_polls > 0
            self.server.starting_polls -= 1
            body = fixture("room_status-starting.json" if starting else "room_status-ready.json")
            self.reply(200, body, ctype="application/json")
        else:
            self.reply(404)


class UploadTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.zip = os.path.join(self.dir.name, "AP_1.zip")
        with zipfile.ZipFile(self.zip, "w") as z:
            z.writestr("AP_1.archipelago", b"multidata")
        self.events = []

    def site(self, **kw) -> FakeSite:
        site = FakeSite(**kw)
        self.addCleanup(site.shutdown)
        self.addCleanup(site.server_close)
        return site

    def test_uploads_opens_a_room_and_waits_for_its_port(self):
        site = self.site(starting_polls=2)
        sleeps = []
        room = host.upload(self.zip, site.url, self.events.append, sleep=sleeps.append)
        self.assertEqual(room, {"event": "room", "url": f"{site.url}/room/RoomId1", "address": "127.0.0.1:38281"})
        self.assertEqual(len(sleeps), 2)
        self.assertIn(b'name="file"; filename="AP_1.zip"', site.upload)
        self.assertIn(b"multidata", site.upload)
        new_room = next(r for r in site.requests if r[1] == "/new_room/SeedId1")
        self.assertEqual(new_room[2], "session=abc")  # the room is owned by the session that uploaded
        self.assertTrue(all(e["event"] == "progress" for e in self.events))

    def test_a_failed_poll_is_retried(self):
        site = self.site(starting_polls=0, failing_polls=2)
        room = host.upload(self.zip, site.url, self.events.append, sleep=lambda _: None)
        self.assertEqual(room["address"], "127.0.0.1:38281")

    def test_server_error_is_not_called_a_connection_problem(self):
        site = self.site()
        with self.assertRaises(host.HostError) as caught:
            host.upload(self.zip, site.url + "/missing", self.events.append, sleep=lambda _: None)
        self.assertIn("HTTP 404", caught.exception.message)

    def test_rejected_upload_says_why(self):
        site = self.site(accept=False)
        with self.assertRaises(host.HostError) as caught:
            host.upload(self.zip, site.url, self.events.append, sleep=lambda _: None)
        self.assertIn("Not recognized file format", caught.exception.message)

    def test_room_that_never_starts_gives_up(self):
        site = self.site(starting_polls=10**6)
        with self.assertRaises(host.HostError) as caught:
            host.upload(self.zip, site.url, self.events.append, wait=0, sleep=lambda _: None)
        self.assertIn("didn't start", caught.exception.message)

    def test_unreachable_site(self):
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        with self.assertRaises(host.HostError) as caught:
            host.upload(self.zip, f"http://127.0.0.1:{port}", self.events.append)
        self.assertIn("internet", caught.exception.message)


class InspectWireTests(unittest.TestCase):
    def test_inspect_replies_in_utf8_without_crlf(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "zoe.yaml")
            with open(path, "w", encoding="utf-8") as f:
                f.write("name: Zoë\ngame: Pokemon Emerald\n")
            env = {**os.environ, "PALLAGO_AP_USER_DIR": os.path.join(d, "user")}
            run = subprocess.run([sys.executable, os.path.join(HERE, "host.py"), "inspect", path],
                                 capture_output=True, env=env, timeout=120)
            self.assertNotIn(b"\r\n", run.stdout)
            self.assertEqual(json.loads(run.stdout.decode("utf-8"))["players"][0]["name"], "Zoë")
            self.assertTrue(os.path.isdir(os.path.join(d, "user", "data")))


    def test_inspect_marks_a_game_that_needs_its_rom_to_shuffle(self):
        with tempfile.TemporaryDirectory() as d:
            files = [one_player(d, "Mario", "Super Mario World"), emerald(d, "Ash")]
            event = run_inspect(d, files)
        self.assertEqual([(p["name"], p.get("needs_rom")) for p in event["players"]], [("Mario", True), ("Ash", None)])


class ServeTests(unittest.TestCase):
    def test_serves_on_localhost_and_stops_when_stdin_closes(self):
        with tempfile.TemporaryDirectory() as d:
            game = host.generate([emerald(d, "Ash")], os.path.join(d, "out"), lambda _: None)
            env = {**os.environ, "PALLAGO_AP_USER_DIR": os.path.join(d, "user")}
            proc = subprocess.Popen([sys.executable, os.path.join(HERE, "host.py"), "serve", game,
                                     "--host", "127.0.0.1", "--port", "0"],
                                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                    env=env, text=True)
            try:
                event = json.loads(proc.stdout.readline())
                self.assertEqual(event["event"], "serving")
                self.assertGreater(event["port"], 0)
                with socket.create_connection(("127.0.0.1", event["port"]), timeout=5):
                    pass
                proc.stdin.close()
                self.assertEqual(proc.wait(timeout=30), 0)
                self.assertTrue(any(f.endswith(".apsave") for f in os.listdir(os.path.join(d, "out"))))
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()
                proc.stdout.close()

    # flows: Continue serves the kept zip again, so a check made before a restart must still be made after.
    def test_a_check_survives_stopping_and_serving_the_same_zip_again(self):
        from websockets.sync.client import connect

        def serve(game, env):
            proc = subprocess.Popen([sys.executable, os.path.join(HERE, "host.py"), "serve", game,
                                     "--host", "127.0.0.1", "--port", "0"],
                                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                    env=env, text=True)
            return proc, json.loads(proc.stdout.readline())["port"]

        def connected(ws):
            while True:
                for packet in json.loads(ws.recv(timeout=30)):
                    if packet["cmd"] == "Connected":
                        return packet

        def join(port):
            ws = connect(f"ws://127.0.0.1:{port}", open_timeout=10)
            json.loads(ws.recv(timeout=30))  # RoomInfo
            ws.send(json.dumps([{"cmd": "Connect", "password": "", "game": "Pokemon Emerald", "name": "Ash",
                                 "uuid": "test", "version": {"major": 0, "minor": 6, "build": 0, "class": "Version"},
                                 "items_handling": 0, "tags": [], "slot_data": False}]))
            return ws, connected(ws)

        def stop(proc):
            proc.stdin.close()
            self.assertEqual(proc.wait(timeout=30), 0)
            proc.stdout.close()

        with tempfile.TemporaryDirectory() as d:
            game = host.generate([emerald(d, "Ash")], os.path.join(d, "out"), lambda _: None)
            env = {**os.environ, "PALLAGO_AP_USER_DIR": os.path.join(d, "user")}
            proc, port = serve(game, env)
            try:
                ws, first = join(port)
                location = first["missing_locations"][0]
                ws.send(json.dumps([{"cmd": "LocationChecks", "locations": [location]}]))
                ws.send(json.dumps([{"cmd": "Sync"}]))
                ws.recv(timeout=30)  # the server has handled the check before it answers the Sync
                ws.close()
            finally:
                if proc.poll() is None:
                    stop(proc)
            self.assertTrue(os.path.exists(os.path.splitext(game)[0] + ".apsave"))
            proc, port = serve(game, env)
            try:
                ws, again = join(port)
                ws.close()
                self.assertIn(location, again["checked_locations"])
            finally:
                stop(proc)

    def test_main_reports_errors_as_events(self):
        out = io.StringIO()
        code = host.main(["inspect", "/nonexistent/x.yaml"], out, io.StringIO())
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out.getvalue())["problems"][0]["file"], "/nonexistent/x.yaml")


# snes-sni: worlds that read their base ROM while generating. host.py runs as pallago runs it, in its
# own process with its own user folder, under a timeout so a file dialog fails the test instead of hanging.
GENERATE_TIMEOUT = 120
ROM_DIR_ENV = "PALLAGO_TEST_ROM_DIR"


def run_generate(directory: str, files: list[str], roms: dict[str, str] | None = None) -> tuple[dict, float]:
    """The last event of `host.py generate` and how long it took."""
    args = [sys.executable, os.path.join(HERE, "host.py"), "generate", "--out", os.path.join(directory, "out")]
    for game, path in (roms or {}).items():
        args += ["--rom", game, path]
    env = {**os.environ, "PALLAGO_AP_USER_DIR": os.path.join(directory, "user")}
    start = time.monotonic()
    run = subprocess.run(args + files, capture_output=True, env=env, stdin=subprocess.DEVNULL, timeout=GENERATE_TIMEOUT)
    lines = run.stdout.decode().strip().splitlines()
    return (json.loads(lines[-1]) if lines else {"event": "none", "stderr": run.stderr.decode()[-2000:]}), time.monotonic() - start


def run_inspect(directory: str, files: list[str]) -> dict:
    """The last event of `host.py inspect`, with Archipelago's user folder in directory."""
    env = {**os.environ, "PALLAGO_AP_USER_DIR": os.path.join(directory, "user")}
    run = subprocess.run([sys.executable, os.path.join(HERE, "host.py"), "inspect", *files],
                         capture_output=True, env=env, stdin=subprocess.DEVNULL, timeout=GENERATE_TIMEOUT)
    lines = run.stdout.decode().strip().splitlines()
    return json.loads(lines[-1]) if lines else {"event": "none", "stderr": run.stderr.decode()[-2000:]}


def one_player(directory: str, name: str, game: str) -> str:
    return player_file(directory, f"{name}.yaml", f"name: {name}\ngame: {json.dumps(game)}\n{json.dumps(game)}: {{}}\n")


def games_table() -> list[str]:
    import play
    return list(play.rom_games())


def real_rom(game: str) -> str | None:
    """A ROM for game from $PALLAGO_TEST_ROM_DIR: a plain file whose MD5 is one Archipelago knows for it."""
    folder = os.environ.get(ROM_DIR_ENV)
    if not folder:
        return None
    import catalog
    hashes = next((g["hashes"] for g in catalog.list_roms()["games"] if g["game"] == game), [])
    for name in sorted(os.listdir(folder)):
        path = os.path.join(folder, name)
        if os.path.isfile(path):
            with open(path, "rb") as f:
                if hashlib.md5(f.read()).hexdigest() in hashes:
                    return path
    return None


class GenerateRomTests(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)

    def test_a_world_missing_its_rom_fails_at_once_in_plain_words(self):
        event, took = run_generate(self.dir.name, [one_player(self.dir.name, "Mario", "Super Mario World")])
        self.assertEqual(event, {"event": "error", "player": "Mario", "message": host.NEEDS_ROM.format(what="Super Mario World")})
        self.assertLess(took, 60)

    def test_a_friends_game_missing_its_rom_names_the_player(self):
        files = [emerald(self.dir.name, "Ash"), one_player(self.dir.name, "Misty", "Super Mario World")]
        event, _ = run_generate(self.dir.name, files)
        self.assertEqual(event["message"], host.NEEDS_ROM.format(what="Misty's Super Mario World"))
        self.assertEqual(event["player"], "Misty")

    def test_the_rom_given_stays_out_of_host_yaml_which_lands_in_the_user_folder(self):
        rom = os.path.join(self.dir.name, "given-rom.gba")
        with open(rom, "wb") as f:
            f.write(b"\0" * 16)
        dev_yaml = os.path.join(os.getcwd(), "host.yaml")  # the tests run inside the Archipelago checkout
        before = open(dev_yaml, "rb").read() if os.path.exists(dev_yaml) else None
        event, _ = run_generate(self.dir.name, [emerald(self.dir.name, "Ash")], {"Pokemon Emerald": rom})
        self.assertEqual(event["event"], "generated", event)
        with open(os.path.join(self.dir.name, "user", "host.yaml"), encoding="utf-8") as f:
            self.assertNotIn("given-rom", f.read())
        self.assertEqual(open(dev_yaml, "rb").read() if os.path.exists(dev_yaml) else None, before)


class GamesTableGenerateTest(unittest.TestCase):
    """Every game pallago lists (the files in games/) must load and shuffle on its own with default
    options in pallago's runtime. A world that reads its base ROM while generating must fail fast in plain
    words without one, and generate with a real one. A Link to the Past, Lufia II and MegaMan Battle Network 3
    check the ROM's MD5, and Super Mario World decompresses graphics from it, so no synthetic ROM passes
    them (measured): their success case runs only when $PALLAGO_TEST_ROM_DIR holds the real ROM."""

    def generate(self, game: str) -> tuple[str, dict, dict | None]:
        with tempfile.TemporaryDirectory() as d:
            files = [one_player(d, "P1", game)]
            event, _ = run_generate(d, files)
        with_rom = None
        if event.get("message") == host.NEEDS_ROM.format(what=game) and (rom := real_rom(game)):
            with tempfile.TemporaryDirectory() as d:
                with_rom, _ = run_generate(d, [one_player(d, "P1", game)], {game: rom})
        return game, event, with_rom

    def test_every_listed_game_generates(self):
        games = games_table()
        self.assertGreaterEqual(len(games), 16)
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(self.generate, games))
        # rom-warning: inspect warns exactly for the games that fail to shuffle without their ROM.
        with tempfile.TemporaryDirectory() as d:
            inspected = run_inspect(d, [one_player(d, f"P{i}", game) for i, game in enumerate(games)])
        warned = {p["game"] for p in inspected["players"] if p.get("needs_rom")}
        missing = {game for game, event, _ in results if event.get("message") == host.NEEDS_ROM.format(what=game)}
        self.assertEqual(warned, missing)
        for game, event, with_rom in results:
            with self.subTest(game=game):
                if event.get("event") == "generated":
                    continue
                # finished-rom: these settings come only from the game's website, so default options can't shuffle.
                import play
                if play.rom_games()[game].get("finished_rom", {}).get("made_from") == "settings":
                    self.assertEqual(event.get("event"), "error", event)
                    self.assertIn("FFR settings submitted with no key", event.get("message", ""))
                    continue
                self.assertEqual(event, {"event": "error", "player": "P1", "message": host.NEEDS_ROM.format(what=game)})
                if with_rom is None:
                    self.skipTest(f"{game} reads its real base ROM while generating; set {ROM_DIR_ENV} to a folder holding it")
                self.assertEqual(with_rom["event"], "generated", with_rom)



class ArchipelagoStateTest(unittest.TestCase):
    """The suite runs Archipelago in this process, so its settings must stay out of the dev checkout (issue #62)."""

    def test_settings_never_autosave_and_live_in_a_temp_folder(self):
        import settings
        import Utils
        self.assertTrue(settings.skip_autosave)
        self.assertTrue(os.environ.get("PALLAGO_AP_USER_DIR"))
        self.assertEqual(Utils.user_path(), os.environ["PALLAGO_AP_USER_DIR"])


if __name__ == "__main__":
    unittest.main()
