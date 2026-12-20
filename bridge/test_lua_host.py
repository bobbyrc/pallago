"""Tests for ra_lua_host.py: the memory model against a fake RetroArch, and the real connector scripts.

Run from bridge/: AP_SRC=<Archipelago source> ../helper/.dev/venv/bin/python -m unittest test_lua_host -v
"""

import asyncio
import json
import logging
import os
import random
import socket
import tempfile
import threading
import time
import unittest

from ra_bizhawk_bridge import RetroArch, RetroArchError
from ra_lua_host import DirectConsole, HostError, LuaHost, RetroArchConsole, is_ready, run

LUA_DIR = os.path.join(os.environ["AP_SRC"], "data", "lua")
OOT_PAYLOAD = {"items": [], "playerNames": ["Alice"], "triggerDeath": False,
               "collectibleOverrides": 0, "collectibleOffsets": {}}
TLOZ_PAYLOAD = {"items": [], "messages": {}, "shops": {"left": 0, "middle": 0, "right": 0}, "bonusItems": []}
GAMES = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "games")


def lua_host(connector: str) -> dict:
    """The lua_host key (port and ready check) of the games/ file that runs connector."""
    for name in sorted(os.listdir(GAMES)):
        if name.endswith(".json"):
            with open(os.path.join(GAMES, name), encoding="utf-8") as f:
                game = json.load(f)
            if game.get("connector") == connector:
                return game["lua_host"]
    raise KeyError(connector)


OOT = lua_host("connector_oot.lua")


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def oot_rdram() -> bytearray:
    rdram = bytearray(8 << 20)
    rdram[0x1C6E90 + 0x15D4:0x1C6E90 + 0x15D8] = (0x80400000).to_bytes(4, "big")  # rando context pointer
    rdram[0x400000:0x400004] = (0x80400100).to_bytes(4, "big")  # coop context pointer
    return rdram


def ines() -> tuple[bytes, bytes]:
    prg = bytes((i * 7) & 0xFF for i in range(0x4000))
    return bytes([0x4E, 0x45, 0x53, 0x1A, 1, 0]) + bytes(10) + prg, prg


class _Protocol(asyncio.DatagramProtocol):
    def __init__(self, fake):
        self.fake = fake

    def datagram_received(self, data, addr):
        for line in data.decode().splitlines():
            reply = self.fake.command(line)
            if reply is not None:
                self.fake.transport.sendto(reply.encode() + b"\n", addr)


class FakeRetroArch:
    """RetroArch's network commands over UDP, answered on a background thread.

    The game advances only on GET_STATUS while PLAYING (one frame per status query), so the reads
    following a batch's GET_STATUS see one game frame. PAUSE_TOGGLE takes effect after two more
    commands, the lag the real core shows. Core memory is in the core's own order (N64: words
    little-endian); poke/peek use BizHawk's big-endian view.
    """

    def __init__(self, system: str, size: int, swap: bool):
        self.system, self.core, self.swap = system, bytearray(size), swap
        self.state, self.countdown = "PLAYING", 0
        self.on_frame = None  # called with the core on each frame the game runs
        self.log: list[str] = []  # every command line, in arrival order
        self.loop = asyncio.new_event_loop()
        self.thread = threading.Thread(target=self.loop.run_forever, daemon=True)
        self.thread.start()
        self.transport = asyncio.run_coroutine_threadsafe(self._open(), self.loop).result()
        self.port = self.transport.get_extra_info("sockname")[1]

    async def _open(self):
        transport, _ = await self.loop.create_datagram_endpoint(lambda: _Protocol(self),
                                                                local_addr=("127.0.0.1", 0))
        return transport

    async def _shutdown(self):
        self.transport.close()
        await asyncio.sleep(0)

    def close(self):
        asyncio.run_coroutine_threadsafe(self._shutdown(), self.loop).result(5)
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.thread.join(5)
        self.loop.close()

    def command(self, line: str):
        self.log.append(line)
        name, *args = line.split(" ")
        if name == "PAUSE_TOGGLE":
            self.countdown = 2
            return None
        if self.countdown:
            self.countdown -= 1
            if not self.countdown:
                self.state = "PAUSED" if self.state == "PLAYING" else "PLAYING"
        if name == "GET_STATUS":
            if self.state == "PLAYING" and self.on_frame:
                self.on_frame(self.core)
            return f"GET_STATUS {self.state} {self.system},game,crc32=1234"
        if name == "READ_CORE_MEMORY":
            addr, n = int(args[0], 16), int(args[1])
            if addr + n > len(self.core):
                return f"READ_CORE_MEMORY {args[0]} -1 no descriptor"
            return f"READ_CORE_MEMORY {args[0]} " + " ".join(f"{b:02x}" for b in self.core[addr:addr + n])
        if name == "WRITE_CORE_MEMORY":
            addr, data = int(args[0], 16), bytes(int(x, 16) for x in args[1:])
            if addr + len(data) > len(self.core):
                return f"WRITE_CORE_MEMORY {args[0]} -1 out of range"
            self.core[addr:addr + len(data)] = data
            return f"WRITE_CORE_MEMORY {args[0]} {len(data)}"
        return None

    def at(self, addr: int) -> int:
        """BizHawk byte address -> core index."""
        return addr ^ 3 if self.swap else addr

    def poke(self, addr: int, data: bytes) -> None:
        for i, b in enumerate(data):
            self.core[self.at(addr + i)] = b

    def peek(self, addr: int, n: int) -> bytes:
        return bytes(self.core[self.at(addr + i)] for i in range(n))


class N64ConsoleTests(unittest.TestCase):
    def setUp(self):
        self.fake = FakeRetroArch("nintendo_64", 8 << 20, swap=True)
        self.console = RetroArchConsole(RetroArch("127.0.0.1", self.fake.port), "nintendo_64")

    def tearDown(self):
        self.console.ra.sock.close()
        self.console.loop.close()
        self.fake.close()

    def test_matches_direct_console_on_the_same_bytes(self):
        data = bytes(random.Random(7).randrange(256) for _ in range(0x3000))
        self.fake.poke(0x1000, data)
        direct = DirectConsole({"RDRAM": bytearray(8 << 20)}, "RDRAM")
        direct.write("RDRAM", 0x1000, data)
        for settled in (False, True):  # the first frame fetches its pages one by one, so it is retried
            for addr, n in [(0x1000, 4), (0x1001, 7), (0x13FE, 9), (0x2222, 1000)]:
                self.assertEqual(self.console.read("RDRAM", addr, n), direct.read("RDRAM", addr, n))
            self.assertEqual(self.console.end_tick(), settled)
        for addr, new in [(0x1002, b"\xaa\xbb\xcc\xdd\xee"), (0x13FF, b"\x01\x02"), (0x2FF0, bytes(range(40)))]:
            direct.write("RDRAM", addr, new)
            for _ in range(2):  # a write reaching an unlearned page fetches twice, so that frame is retried
                self.console.write("RDRAM", addr, new)
                self.assertEqual(self.console.read("RDRAM", addr, len(new)), direct.read("RDRAM", addr, len(new)))
                if self.console.end_tick():
                    break
            else:
                self.fail(f"the write at {addr:#x} never settled")
        self.assertEqual(self.fake.peek(0x1000, 0x3000), direct.read("RDRAM", 0x1000, 0x3000))

    def test_reads_only_frame_sends_no_pause_and_next_frame_batches_learned_pages(self):
        self.console.read("RDRAM", 0x100, 4)
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.log, ["GET_STATUS", "READ_CORE_MEMORY 0 1024"])
        self.fake.log.clear()
        self.console.read("RDRAM", 0x2000, 4)
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.log, ["GET_STATUS", "READ_CORE_MEMORY 0 1024", "READ_CORE_MEMORY 2000 1024"])

    def test_frame_that_fetched_twice_is_thrown_away_and_its_retry_fetches_once(self):
        self.console.read("RDRAM", 0x100, 4)
        self.console.read("RDRAM", 0x2000, 4)  # a second fetch, answered on a later game frame
        self.assertFalse(self.console.end_tick())
        self.fake.log.clear()
        self.console.read("RDRAM", 0x100, 4)
        self.console.read("RDRAM", 0x2000, 4)
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.log, ["GET_STATUS", "READ_CORE_MEMORY 0 1024", "READ_CORE_MEMORY 2000 1024"])

    def test_read_after_the_last_write_is_checked_too(self):
        X, Y = 0x80, 0x90
        self.fake.on_frame = lambda core: core.__setitem__(self.fake.at(X), (core[self.fake.at(X)] + 1) & 0xFF)
        self.console.write("RDRAM", Y, b"\x77")
        self.console.read("RDRAM", X, 1)  # feeds the reply, so it must match the paused game as well
        self.assertFalse(self.console.end_tick())
        self.assertEqual(self.fake.peek(Y, 1), b"\x00")
        self.assertEqual(self.fake.state, "PLAYING")

    def test_frame_with_a_write_pauses_writes_and_resumes(self):
        self.console.write("RDRAM", 0x40, b"\x12\x34")
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.peek(0x40, 2), b"\x12\x34")
        self.assertEqual(self.fake.state, "PLAYING")
        self.assertEqual(self.fake.log.count("PAUSE_TOGGLE"), 2)

    def test_frame_writing_current_values_sends_nothing(self):
        self.fake.poke(0x40, b"\x33\x44")
        self.console.read("RDRAM", 0x40, 2)
        self.console.write("RDRAM", 0x40, b"\x33\x44")
        self.fake.log.clear()
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.log, [])

    def test_frame_whose_read_changed_before_the_pause_is_thrown_away(self):
        X, Y = 0x80, 0x90
        self.fake.poke(X, b"\x01")
        self.fake.on_frame = lambda core: core.__setitem__(self.fake.at(X), (core[self.fake.at(X)] + 1) & 0xFF)
        self.console.read("RDRAM", X, 1)
        self.console.write("RDRAM", Y, b"\x77")
        self.assertFalse(self.console.end_tick())
        self.assertEqual(self.fake.peek(Y, 1), b"\x00")
        self.assertEqual(self.fake.state, "PLAYING")

    def test_already_paused_by_the_player_is_not_toggled(self):
        self.fake.state = "PAUSED"
        self.console.write("RDRAM", 0x50, b"\x99")
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.peek(0x50, 1), b"\x99")
        self.assertNotIn("PAUSE_TOGGLE", self.fake.log)
        self.assertEqual(self.fake.state, "PAUSED")

    def test_a_lost_unpause_holds_back_writes_until_the_game_runs(self):
        command, toggles = self.fake.command, []

        def lose_the_unpause(line):
            if line == "PAUSE_TOGGLE":
                toggles.append(line)
                if len(toggles) == 2:
                    return None  # RetroArch never sees our unpause
            return command(line)
        self.fake.command = lose_the_unpause
        self.console.write("RDRAM", 0x40, b"\x01")
        with self.assertLogs("lua", "WARNING"):
            self.assertTrue(self.console.end_tick())  # written while paused, and checked
        self.assertEqual(self.fake.state, "PAUSED")
        # PAUSED now may be our pause still showing, so a frame cannot know the game is frozen: it writes nothing.
        self.console.write("RDRAM", 0x41, b"\x02")
        self.assertFalse(self.console.end_tick())
        self.assertEqual(self.fake.peek(0x41, 1), b"\x00")
        self.fake.state = "PLAYING"  # the player resumes the game
        self.console.write("RDRAM", 0x41, b"\x02")
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.peek(0x41, 1), b"\x02")
        self.assertEqual(self.fake.state, "PLAYING")

    def test_out_of_range_and_unknown_domain_raise(self):
        with self.assertRaises(IndexError):
            self.console.read("RDRAM", (8 << 20) - 2, 4)
        with self.assertRaises(ValueError):
            self.console.read("nope", 0, 1)


class NesConsoleTests(unittest.TestCase):
    def setUp(self):
        rom, self.prg = ines()
        self.fake = FakeRetroArch("nes", 0x10000, swap=False)
        self.console = RetroArchConsole(RetroArch("127.0.0.1", self.fake.port), "nes", rom)

    def tearDown(self):
        self.console.ra.sock.close()
        self.console.loop.close()
        self.fake.close()

    def test_prg_rom_comes_from_the_file_and_refuses_writes(self):
        self.assertEqual(self.console.read("PRG ROM", 0x10, 4), self.prg[0x10:0x14])
        with self.assertRaises(ValueError):
            self.console.write("PRG ROM", 0, b"\x00")
        with self.assertRaises(IndexError):
            self.console.read("PRG ROM", 0x3FFF, 2)
        self.assertEqual(self.fake.log, [])

    def test_wram_and_system_bus_share_memory_and_ram_is_small(self):
        self.fake.core[0x6000:0x6002] = b"\x05\x06"
        self.assertEqual(self.console.read("System Bus", 0x6000, 2), b"\x05\x06")
        self.console.write("WRAM", 0, b"\x09")
        self.assertEqual(self.console.read("System Bus", 0x6000, 1), b"\x09")
        self.assertTrue(self.console.end_tick())
        self.assertEqual(self.fake.core[0x6000], 9)
        self.assertEqual(self.console.domains(), ["WRAM", "RAM", "System Bus", "PRG ROM"])
        with self.assertRaises(IndexError):
            self.console.read("RAM", 0x7FF, 2)


class SandboxTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.lines = []

    def host(self, lua: str) -> LuaHost:
        with open(os.path.join(self.tmp.name, "probe.lua"), "w") as f:
            f.write(lua)
        host = LuaHost("probe.lua", self.tmp.name, DirectConsole({"RDRAM": bytearray(16)}, "RDRAM"),
                       log=self.lines.append)
        self.addCleanup(host.stop)
        return host

    def test_a_script_reaches_no_python_files_processes_or_native_code(self):
        self.host("""
            for _, n in ipairs({"python", "os", "io", "debug", "load", "loadfile", "loadstring", "dofile"}) do
                print("global " .. n, tostring(_G[n]))
            end
            for _, n in ipairs({"python", "os", "io", "debug"}) do
                print("loaded " .. n, tostring(package.loaded[n]), (pcall(require, n)))
            end
            print("loadlib", tostring(package.loadlib), "cpath", "[" .. package.cpath .. "]")
            print("dunder", (pcall(function() return emu.framecount.__class__ end)))
            print("bound", (pcall(function() return socket.bind.__self__ end)))
        """.replace("socket.bind", "require('socket').bind")).frame()
        for n in ("python", "os", "io", "debug", "load", "loadfile", "loadstring", "dofile"):
            self.assertEqual(self.lines.count(f"global {n} nil"), 1, (n, self.lines))
        for n in ("python", "os", "io", "debug"):
            self.assertIn(f"loaded {n} nil False", self.lines)
        self.assertIn("loadlib nil cpath []", self.lines)
        self.assertIn("dunder False", self.lines)
        self.assertIn("bound False", self.lines)

    def test_a_line_longer_than_the_cap_closes_its_connection(self):
        host = self.host("emu.frameadvance()")
        host.start()
        listener, err = host._bind(None, 0)
        self.assertIsNone(err)
        port = host.listeners[0].sock.getsockname()[1]
        peer = socket.create_connection(("127.0.0.1", port))
        self.addCleanup(peer.close)

        def flood():
            try:
                peer.sendall(b"x" * ((1 << 20) + 65536))
            except OSError:
                pass  # the host closed the connection
        sender = threading.Thread(target=flood, daemon=True)
        sender.start()
        listener["settimeout"](listener, 5)
        client, err = listener["accept"](listener)
        self.assertIsNone(err)
        client["settimeout"](client, 5)
        self.assertEqual(client["receive"](client), (None, "closed"))
        self.assertEqual(host.clients, [])
        sender.join(5)


class ArmedConsole(DirectConsole):
    """Drops frames that read memory once `armed` is set, as frames that could not be checked would (at most `limit`)."""

    def __init__(self, *args, limit=None, **kwargs):
        super().__init__(*args, **kwargs)
        self.armed = threading.Event()
        self.reads = 0
        self.limit, self.drops = limit, 0

    def read(self, domain, addr, n):
        self.reads += 1
        return super().read(domain, addr, n)

    def end_tick(self):
        reads, self.reads = self.reads, 0
        if self.armed.is_set() and reads and (self.limit is None or self.drops < self.limit):
            self.drops += 1
            return False
        return True


class ScriptTests(unittest.TestCase):
    def setUp(self):
        self.lines: list[str] = []

    def _play(self, script, console, payload, port, drop=False):
        """Runs the script, connects one client that sends payload, and returns (reply lines, frames ok)."""
        mapped = free_port()
        host = LuaHost(script, LUA_DIR, console, ports={port: mapped}, log=self.lines.append)
        replies = []

        def client():
            deadline = time.monotonic() + 5
            while True:
                try:
                    s = socket.create_connection(("127.0.0.1", mapped), timeout=5)
                    break
                except OSError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(0.01)
            with s:
                if drop:
                    console.armed.set()
                s.sendall(json.dumps(payload).encode() + b"\n")
                replies.append(s.makefile("rb").readline())

        t = threading.Thread(target=client, daemon=True)
        t.start()
        ok = True
        # A time bound, not a frame count: frames after the accept are instant, so a count could run out before a slow
        # client thread had sent anything, and stop() would then cut its connection.
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if not host.frame():
                ok = False
                break
            if not t.is_alive():
                break
        host.stop()
        t.join(5)
        return replies, ok

    def test_oot_script_replies_to_one_payload(self):
        replies, ok = self._play("connector_oot.lua", DirectConsole({"RDRAM": oot_rdram()}, "RDRAM"),
                                 OOT_PAYLOAD, 28921)
        self.assertTrue(ok, self.lines)
        self.assertIn(b'"scriptVersion"', replies[0])

    def test_tloz_script_replies_to_one_payload(self):
        memories = {"WRAM": bytearray(0x2000), "RAM": bytearray(0x800), "PRG ROM": bytearray(0x20000)}
        replies, ok = self._play("connector_tloz.lua", DirectConsole(memories, "RAM", order=["WRAM", "RAM", "System Bus", "PRG ROM"]),
                                 TLOZ_PAYLOAD, 52980)
        self.assertTrue(ok, self.lines)
        self.assertIn(b'"gameMode"', replies[0])

    def test_frame_that_cannot_be_checked_sends_nothing(self):
        console = ArmedConsole({"RDRAM": oot_rdram()}, "RDRAM")
        replies, ok = self._play("connector_oot.lua", console, OOT_PAYLOAD, 28921, drop=True)
        self.assertFalse(ok)
        self.assertEqual(replies, [b""])

    def test_dropped_frame_keeps_the_connection_and_the_reload_answers_the_same_request(self):
        console = ArmedConsole({"RDRAM": oot_rdram()}, "RDRAM", limit=1)
        mapped = free_port()
        host = LuaHost("connector_oot.lua", LUA_DIR, console, ports={28921: mapped}, log=self.lines.append)
        seen = []

        def client():
            deadline = time.monotonic() + 5
            while True:
                try:
                    s = socket.create_connection(("127.0.0.1", mapped), timeout=10)
                    break
                except OSError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(0.01)
            with s:
                console.armed.set()
                s.sendall(json.dumps(OOT_PAYLOAD).encode() + b"\n")
                f = s.makefile("rb")
                seen.append(f.readline())  # the reply to the request the dropped frame had read
                s.settimeout(0.5)
                try:
                    seen.append(f.readline() or b"EOF")
                except socket.timeout:
                    seen.append(b"nothing more")

        t = threading.Thread(target=client, daemon=True)
        t.start()
        dropped = 0
        deadline = time.monotonic() + 10
        while t.is_alive() and time.monotonic() < deadline:
            if not host.frame():
                dropped += 1  # the script is reloaded by the next frame() call, on the same sockets
        host.stop()
        t.join(5)
        self.assertEqual(dropped, 1, self.lines[-8:])
        self.assertTrue(host.ended.startswith("frame thrown away"), host.ended)
        self.assertEqual(host.accepted, 1)
        self.assertIn(b'"scriptVersion"', seen[0])
        self.assertEqual(seen[1:], [b"nothing more"], seen)

    def test_run_reloads_oot_script_when_no_client_connects(self):
        stop = threading.Event()
        errors = []
        ports = {28921: free_port()}

        def target():
            try:
                run("connector_oot.lua", LUA_DIR, lambda: DirectConsole({"RDRAM": oot_rdram()}, "RDRAM"),
                    port=OOT["port"], ready=OOT["ready"], fps=500, ready_timeout=5, ports=ports, stop=stop,
                    log=self.lines.append)
            except Exception as exc:  # surfaced by the assertions below
                errors.append(exc)

        t = threading.Thread(target=target, daemon=True)
        t.start()
        deadline = time.monotonic() + 15
        while sum(1 for line in self.lines if line.startswith("starting")) < 2 and time.monotonic() < deadline:
            time.sleep(0.05)
        stop.set()
        t.join(5)
        self.assertFalse(t.is_alive())
        self.assertEqual(errors, [])
        self.assertGreaterEqual(sum(1 for line in self.lines if line.startswith("starting")), 2, self.lines)
        # The reload line says why the run ended, the script's own last words, and whether a client ever connected.
        self.assertIn("connector_oot.lua ended (the script returned; its last message: Connection failed, ensure "
                      "OoTClient is running and rerun connector_oot.lua; client connections accepted: 0); "
                      "reloading in 1 s", self.lines)

    def test_run_listens_for_the_client_before_the_game_is_ready(self):
        # The live run: OoTClient dialled before the script had bound its port, macOS refused both localhost
        # addresses, asyncio raised a plain OSError the client does not retry, and it never connected again.
        rdram = bytearray(8 << 20)  # no context pointers yet: the game is still booting
        stop, listening = threading.Event(), threading.Event()
        ports = {28921: free_port()}
        t = threading.Thread(target=run, daemon=True, args=("connector_oot.lua", LUA_DIR,
                                                            lambda: DirectConsole({"RDRAM": rdram}, "RDRAM")),
                             kwargs=dict(port=OOT["port"], ready=OOT["ready"], fps=500, ready_timeout=30,
                                         ports=ports, stop=stop, listening=listening,
                                         log=self.lines.append))
        t.start()
        try:
            self.assertTrue(listening.wait(5))
            with socket.create_connection(("127.0.0.1", ports[28921]), timeout=10) as s:
                rdram[:] = oot_rdram()
                s.sendall(json.dumps(OOT_PAYLOAD).encode() + b"\n")
                self.assertIn(b'"scriptVersion"', s.makefile("rb").readline())
        finally:
            stop.set()
            t.join(5)

    def test_run_raises_host_error_when_pointers_are_zero(self):
        console = DirectConsole({"RDRAM": bytearray(8 << 20)}, "RDRAM")
        with self.assertRaises(HostError) as cm:
            run("connector_oot.lua", LUA_DIR, lambda: console, port=OOT["port"], ready=OOT["ready"], ready_timeout=0.5,
                stop=threading.Event())
        self.assertIn("couldn't find the game's Archipelago data", str(cm.exception))


class Reads(DirectConsole):
    """A DirectConsole that records its reads and end_tick calls."""

    def __init__(self, memories, main):
        super().__init__(memories, main)
        self.log = []

    def read(self, domain, addr, n):
        self.log.append((domain, addr, n))
        return super().read(domain, addr, n)

    def end_tick(self):
        self.log.append("end_tick")
        return super().end_tick()


class ReadyTests(unittest.TestCase):
    """The games/ files' ready checks, which the host runs before it loads a script (games/README.md)."""

    def test_the_ocarina_check_follows_both_context_pointers(self):
        console = Reads({"RDRAM": oot_rdram()}, "RDRAM")
        self.assertTrue(is_ready(OOT["ready"], console))
        rando = int.from_bytes(oot_rdram()[0x1C6E90 + 0x15D4:][:4], "big")
        self.assertEqual(console.log, [("RDRAM", 0x1C6E90 + 0x15D4, 4), ("RDRAM", rando - 0x80000000, 4), "end_tick"])

    def test_the_ocarina_check_stops_at_a_pointer_outside_rdram(self):
        console = Reads({"RDRAM": bytearray(8 << 20)}, "RDRAM")  # still booting: no context pointer yet
        self.assertFalse(is_ready(OOT["ready"], console))
        self.assertEqual(console.log, [("RDRAM", 0x1C6E90 + 0x15D4, 4), "end_tick"])
        rdram = oot_rdram()
        rando = int.from_bytes(rdram[0x1C6E90 + 0x15D4:][:4], "big")
        rdram[rando - 0x80000000:rando - 0x80000000 + 4] = (0x80800000).to_bytes(4, "big")  # one past the end
        self.assertFalse(is_ready(OOT["ready"], DirectConsole({"RDRAM": rdram}, "RDRAM")))

    def test_the_zelda_check_reads_one_byte_of_ram(self):
        console = Reads({"RAM": bytearray(0x800)}, "RAM")
        self.assertTrue(is_ready(lua_host("connector_tloz.lua")["ready"], console))
        self.assertEqual(console.log, [("RAM", 0, 1), "end_tick"])

    def test_each_port_is_the_one_its_script_binds(self):
        for connector in ("connector_oot.lua", "connector_tloz.lua"):
            with self.subTest(connector=connector), open(os.path.join(LUA_DIR, connector), encoding="utf-8") as f:
                self.assertIn(f"socket.bind('localhost', {lua_host(connector)['port']})", f.read())

    def test_the_host_names_no_game(self):
        # A game's port and ready check live in its games/ file; the host is the same for every Lua game.
        import ast
        import re
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ra_lua_host.py"), encoding="utf-8") as f:
            tree = ast.parse(f.read())
        for node in ast.walk(tree):
            if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body \
                    and isinstance(node.body[0], ast.Expr) and isinstance(node.body[0].value, ast.Constant) \
                    and isinstance(node.body[0].value.value, str):
                node.body = node.body[1:]
        code = ast.unparse(tree)  # no docstrings, no comments
        games = []
        for name in os.listdir(GAMES):
            if name.endswith(".json"):
                with open(os.path.join(GAMES, name), encoding="utf-8") as f:
                    game = json.load(f)
                if "connector" in game:
                    games += [game["connector"], game["game"], game["client"]]
        self.assertTrue(games)
        for word in [*games, "connector_"]:
            with self.subTest(word=word):
                self.assertIsNone(re.search(rf"\b{re.escape(word)}", code, re.I), word)


if __name__ == "__main__":
    logging.basicConfig(level=logging.WARNING)
    unittest.main()
