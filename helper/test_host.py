import http.server
import io
import json
import os
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
import zipfile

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


if __name__ == "__main__":
    unittest.main()
