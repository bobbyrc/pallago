"""Runs Archipelago's own OoT and TLoZ Lua connectors through the real clients and pallago's Lua host.

Each scenario runs twice. The reference run uses DirectConsole (BizHawk semantics: memory acts at once,
the frame is frozen). The system run uses RetroArchConsole talking UDP to FakeRetroArch, the path pallago
uses. Both start from the same memory, get the same items from the same client, and must end with the
same memory, delivered items and location checks.

Run from bridge/: AP_SRC=<Archipelago source> ../helper/.dev/venv/bin/python -m unittest test_lua_games -v
"""

import asyncio
import os
import shutil
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

# Archipelago asks before installing requirements of worlds this venv does not have; the tests never need them.
os.environ.setdefault("SKIP_REQUIREMENTS_UPDATE", "1")

from ra_bizhawk_bridge import RetroArch, swap_words  # noqa: E402
from ra_lua_host import DirectConsole, LuaHost, RetroArchConsole, is_ready  # noqa: E402
from test_lua_host import FakeRetroArch, free_port, lua_host, oot_rdram  # noqa: E402

AP_SRC = os.environ["AP_SRC"]
LUA_DIR = os.path.join(AP_SRC, "data", "lua")
OOT_PORT, TLOZ_PORT = 28921, 52980  # the ports the upstream clients connect to
TIMEOUT = 20.0  # seconds per scenario

ap = {}  # Archipelago modules, loaded by setUpModule
ap_tmp = None

# --- Ocarina of Time: BizHawk addresses in RDRAM ---
RANDO = 0x400000  # rando context, from the pointer at 0x1C6E90 + 0x15D4
COOP = 0x400100  # coop context, from the pointer at RANDO
SAVE = 0x11A5D0
STATE_LOGO = 0x11F200
STATE_MAIN = 0x11B92F
STATE_SUB = 0x11B933
STATE_MENU = 0x1D8DD5  # the game-mode byte the torn write changes
CUR_HEALTH = SAVE + 0x30
ITEM_COUNT = SAVE + 0x90  # internal count of items the game has received
SCENE_FLAGS = SAVE + 0xD4
MIDO_SCENE_FLAGS = SCENE_FLAGS + 0x1C * 0x28  # scene 0x28 (Mido's house), chest flags at offset 0
GLOBAL_CONTEXT = 0x1C84A0
CUR_SCENE = GLOBAL_CONTEXT + 0xA4
PLAYER_SLOT = COOP + 6  # incoming player, then incoming item, written by the script, cleared by the game
ITEM_SLOT = COOP + 8
ROM_NAME = COOP + 20 + 0x800 + 5  # where the script reads the ROM's player name

# --- The Legend of Zelda: NES addresses ---
GAME_MODE = 0x12
SWORD, BOMBS, MAX_BOMBS = 0x657, 0x658, 0x67C
ITEM_GET = 0x505  # the script writes an item code here to show an item get; the game clears it
ITEMS_LOW, ITEMS_HIGH = 0x677, 0x67B  # items obtained: high byte << 8 | low byte
OVERWORLD = 0x67E + 1  # the script's uRange(0x067E, 0x81) with key 0 dropped: list index i is RAM 0x067F + i
NAME_IN_PRG = 0x20  # the script reads PRG 0x1F..0x2F and drops the first byte


def be(data: bytes) -> int:
    return int.from_bytes(data, "big")


def oot_initial() -> bytearray:
    rdram = oot_rdram()
    rdram[RANDO + 0xE9F:RANDO + 0xE9F + 4] = (0x03482000).to_bytes(4, "big")  # master quest table: zeroed memory
    rdram[RANDO + 0xEAD] = 10  # big poes required
    rdram[STATE_LOGO:STATE_LOGO + 4] = (0x12345678).to_bytes(4, "big")  # not the N64 logo: game is running
    rdram[CUR_HEALTH:CUR_HEALTH + 2] = (0x30).to_bytes(2, "big")
    rdram[CUR_SCENE:CUR_SCENE + 2] = (0x55).to_bytes(2, "big")  # Kokiri Forest, not a shop
    rdram[MIDO_SCENE_FLAGS:MIDO_SCENE_FLAGS + 4] = (0x3).to_bytes(4, "big")  # Mido's two top chests opened
    rdram[ROM_NAME:ROM_NAME + 8] = b"PALLAGO\0"
    return rdram


def oot_step(read, write, delivered: list) -> None:
    """The game takes the item the script queued: it clears the slot and bumps the received count."""
    item = be(read(ITEM_SLOT, 2))
    if item:
        delivered.append((be(read(PLAYER_SLOT, 2)), item))
        write(PLAYER_SLOT, bytes(4))  # player and item slots together
        write(ITEM_COUNT, (be(read(ITEM_COUNT, 2)) + 1).to_bytes(2, "big"))


def tloz_initial() -> tuple[bytearray, bytearray]:
    ram, wram = bytearray(0x800), bytearray(0x2000)
    ram[GAME_MODE] = 5  # gameplay
    ram[MAX_BOMBS] = 8
    for off in (10, 14):  # the two overworld locations below, as the client's offsets index them
        ram[OVERWORLD + off] = 0x10
    return ram, wram


def tloz_rom() -> tuple[bytes, bytes]:
    prg = bytearray((i * 7) & 0xFF for i in range(0x20000))  # 8 x 16 KiB
    prg[NAME_IN_PRG:NAME_IN_PRG + 16] = b"PALLAGO".ljust(16, b"\0")  # the script reads 16 bytes from here
    rom = bytes([0x4E, 0x45, 0x53, 0x1A, 8, 0]) + bytes(10) + bytes(prg)
    return rom, bytes(prg)


def tloz_step(read, write, delivered: list) -> None:
    """The game shows an item get the script asked for, then clears the code."""
    code = read(ITEM_GET, 1)[0]
    if code:
        delivered.append(code)
        write(ITEM_GET, b"\x00")


def load_ap() -> None:
    global ap_tmp
    ap_tmp = tempfile.mkdtemp(prefix="lua-games-ap-")
    sys.path.append(AP_SRC)
    argv = sys.argv
    sys.argv = [argv[0], "--nogui"]  # Utils reads --nogui from argv when first imported
    try:
        import Utils
        Utils.user_path.cached_path = Utils.home_path.cached_path = ap_tmp  # as helper/play.py's use_user_dir
        import NetUtils
        import OoTClient
        import Zelda1Client
        from worlds import network_data_package
    finally:
        sys.argv = argv
    ap.update(NetUtils=NetUtils, OoTClient=OoTClient, Zelda1Client=Zelda1Client, pkg=network_data_package)


def setUpModule():
    load_ap()


def tearDownModule():
    shutil.rmtree(ap_tmp, ignore_errors=True)


class GameFake(FakeRetroArch):
    """FakeRetroArch with a game: the game advances on each status query while PLAYING, as in the base class.

    Hooks run only on a frame the game really runs, not during the pause lag after a PAUSE_TOGGLE.
    That lag is where the host's check for a moved frame looks, so a hook there would be a fault of
    the fake, not of the host. `tear` is written once on the first PAUSE_TOGGLE and undone on the next
    game frame: the torn write.
    """

    def __init__(self, system: str, size: int, swap: bool):
        self.step = None  # called on each game frame
        self.tear = None  # (BizHawk address, bytes) for the torn write
        self.torn = False
        self.undo = None
        super().__init__(system, size, swap)
        self.on_frame = self._frame

    def _frame(self, core) -> None:
        if self.undo:
            addr, data = self.undo
            self.poke(addr, data)
            self.undo = None
        if self.step:
            self.step()

    def command(self, line: str):
        if line == "PAUSE_TOGGLE" and self.tear and not self.torn:
            self.torn = True
            addr, data = self.tear
            self.undo = (addr, self.peek(addr, len(data)))
            self.poke(addr, data)
        pending = self.countdown > 0
        hook = self.on_frame
        if pending:
            self.on_frame = None
        try:
            return super().command(line)
        finally:
            self.on_frame = hook


class CountingConsole(RetroArchConsole):
    """Counts the frames whose changed writes were sent (the only ones that may pause the game)."""

    committed = 0

    def _write_cmds(self, written):
        self.committed += 1
        return super()._write_cmds(written)


class HostThread(threading.Thread):
    """Runs LuaHost.frame() in a loop until halted, as ra_lua_host.run does, with no waits."""

    def __init__(self, host: LuaHost, after_frame=None):
        super().__init__(daemon=True)
        self.host, self.after_frame = host, after_frame
        self.stopped = threading.Event()
        self.frames = 0
        self.dropped = 0  # frames returning False: thrown away, or the script ended
        self.error = None

    def run(self) -> None:
        try:
            while not self.stopped.is_set():
                if not self.host.frame():
                    self.dropped += 1
                self.frames += 1
                if self.after_frame:
                    self.after_frame()
        except BaseException as exc:  # surfaced by the test
            self.error = exc

    def halt(self) -> None:
        self.stopped.set()
        self.join(10)
        self.host.stop()


def run_client(ctx_cls, sync, stream_attr: str, port_map: dict, setup, done) -> dict:
    """Runs the client's real sync task on this thread until done(messages) holds.

    The client's sync task is restarted if it dies: the record says so, and the test checks that only the
    expected death happened. Connections to the upstream ports are sent to the host's ports.
    """
    real_open = asyncio.open_connection

    async def connect(host, port, **kwargs):
        assert host == "localhost", host
        return await real_open("127.0.0.1", port_map.get(port, port), **kwargs)

    async def main() -> dict:
        ctx = ctx_cls(None, None)
        messages, connects, crashes = [], [], []

        async def send_msgs(msgs):
            messages.append([dict(m) for m in msgs])

        async def send_connect(*args, **kwargs):
            connects.append(args)

        async def ignore(*args, **kwargs):
            raise AssertionError("client called a server-only method")

        ctx.send_msgs, ctx.send_connect = send_msgs, send_connect
        ctx.update_death_link = ctx.send_death = ignore
        setup(ctx)

        async def supervise():
            while True:
                try:
                    await sync(ctx)
                    return
                except asyncio.CancelledError:
                    raise
                except Exception as exc:
                    crashes.append(repr(exc))
                    streams = getattr(ctx, stream_attr)
                    if streams:
                        streams[1].close()
                    setattr(ctx, stream_attr, None)
                    await asyncio.sleep(0.05)

        task = asyncio.create_task(supervise())
        deadline = time.monotonic() + TIMEOUT
        timed_out = False
        try:
            while not done(messages):
                if task.done():
                    break
                if time.monotonic() > deadline:
                    timed_out = True
                    break
                await asyncio.sleep(0.005)
        finally:
            task.cancel()
            await asyncio.gather(task, return_exceptions=True)
            streams = getattr(ctx, stream_attr)
            if streams:
                streams[1].close()
        return {"messages": messages, "connects": connects, "crashes": crashes, "timed_out": timed_out,
                "finished": task.done() and not task.cancelled()}

    with mock.patch.object(asyncio, "open_connection", connect):
        return asyncio.run(main())


def run_scenario(script, console, port, ports_key, stream_attr, ctx_cls, sync, setup, done, after=None,
                 fake=None) -> dict:
    lines: list[str] = []
    host = LuaHost(script, LUA_DIR, console, ports={ports_key: port}, log=lines.append)
    thread = HostThread(host, after)
    thread.start()
    try:
        result = run_client(ctx_cls, sync, stream_attr, {ports_key: port}, setup, done)
    finally:
        thread.halt()
        if fake is not None:
            fake.close()
        if isinstance(console, RetroArchConsole):
            console.ra.sock.close()
            console.loop.close()
    if thread.error:
        raise thread.error
    result.update(lines=lines, frames=thread.frames, dropped=thread.dropped)
    return result


def normalise(messages) -> list:
    """Each LocationChecks message as a sorted list of ids, kept in order."""
    return [sorted(m["locations"]) for batch in messages for m in batch if m.get("cmd") == "LocationChecks"]


def run_oot(system: bool, torn: bool = False) -> dict:
    oot = ap["OoTClient"]
    items = ap["OoTClient"].network_data_package["games"]["Ocarina of Time"]["item_name_to_id"]
    ids = [items["Progressive Hookshot"], items["Bow"]]
    mido = {oot.oot_loc_name_to_id[n] for n in ("KF Midos Top Left Chest", "KF Midos Top Right Chest")}
    ref = DirectConsole({"RDRAM": oot_initial()}, "RDRAM")
    delivered: list = []

    def setup(ctx):
        ctx.player_names = {0: "Archipelago", 1: "Alice"}
        ctx.items_received = [ap["NetUtils"].NetworkItem(i, 0, 1) for i in ids]

    def done(messages):
        return len(delivered) >= 2 and mido <= {loc for batch in messages for m in batch
                                                  if m.get("cmd") == "LocationChecks" for loc in m["locations"]}

    port = free_port()
    if system:
        fake = GameFake("nintendo_64", 8 << 20, swap=True)
        fake.core[:] = swap_words(bytes(oot_initial()))
        fake.step = lambda: oot_step(fake.peek, fake.poke, delivered)
        if torn:
            fake.tear = (STATE_MENU, b"\x01")
        console = CountingConsole(RetroArch("127.0.0.1", fake.port), "nintendo_64")
        assert is_ready(lua_host("connector_oot.lua")["ready"], console)
        result = run_scenario("connector_oot.lua", console, port, OOT_PORT, "n64_streams", oot.OoTContext,
                              oot.n64_sync_task, setup, done, fake=fake)
        result["memory"] = swap_words(bytes(fake.core))
        result["pauses"] = fake.log.count("PAUSE_TOGGLE")
        result["committed"] = console.committed
        result["fake"] = fake
    else:
        assert is_ready(lua_host("connector_oot.lua")["ready"], ref)
        after = lambda: oot_step(lambda a, n: ref.read("RDRAM", a, n),
                                 lambda a, d: ref.write("RDRAM", a, d), delivered)
        result = run_scenario("connector_oot.lua", ref, port, OOT_PORT, "n64_streams", oot.OoTContext,
                              oot.n64_sync_task, setup, done, after=after)
        result["memory"] = bytes(ref.memories["RDRAM"])
    result.update(delivered=[item for _, item in delivered], expected=[oot.get_item_value(i) for i in ids],
                  checks=normalise(result["messages"]), mido=mido)
    return result


def run_tloz(system: bool) -> dict:
    z = ap["Zelda1Client"]
    pkg = ap["pkg"]["games"]["The Legend of Zelda"]  # AP ids; z.item_ids holds game codes instead
    ram, wram = tloz_initial()
    rom, prg = tloz_rom()
    ids = [pkg["item_name_to_id"]["Sword"], pkg["item_name_to_id"]["Bomb"]]
    expected = {pkg["location_name_to_id"]["White Sword Pond"], pkg["location_name_to_id"]["Letter Cave"]}
    delivered: list = []
    ref = DirectConsole({"WRAM": wram, "RAM": ram, "PRG ROM": bytearray(prg)}, "RAM",
                        order=["WRAM", "RAM", "System Bus", "PRG ROM"])

    def setup(ctx):
        ctx.items_received = [ap["NetUtils"].NetworkItem(i, 0, 1) for i in ids]
        ctx.missing_locations = set(expected)

    def done(messages):
        return len(delivered) >= 2 and expected <= {loc for batch in messages for m in batch
                                                      if m.get("cmd") == "LocationChecks" for loc in m["locations"]}

    port = free_port()
    if system:
        fake = GameFake("nes", 0x10000, swap=False)
        fake.core[0:0x800] = ram
        fake.step = lambda: tloz_step(fake.peek, fake.poke, delivered)
        console = CountingConsole(RetroArch("127.0.0.1", fake.port), "nes", rom)
        assert is_ready(lua_host("connector_tloz.lua")["ready"], console)
        result = run_scenario("connector_tloz.lua", console, port, TLOZ_PORT, "nes_streams", z.ZeldaContext,
                              z.nes_sync_task, setup, done, fake=fake)
        result["ram"], result["wram"] = bytes(fake.core[0:0x800]), bytes(fake.core[0x6000:0x8000])
        result["pauses"] = fake.log.count("PAUSE_TOGGLE")
        result["committed"] = console.committed
    else:
        assert is_ready(lua_host("connector_tloz.lua")["ready"], ref)
        after = lambda: tloz_step(lambda a, n: ref.read("RAM", a, n),
                                  lambda a, d: ref.write("RAM", a, d), delivered)
        result = run_scenario("connector_tloz.lua", ref, port, TLOZ_PORT, "nes_streams", z.ZeldaContext,
                              z.nes_sync_task, setup, done, after=after)
        result["ram"], result["wram"] = bytes(ram), bytes(wram)
    result.update(delivered=delivered, expected_ids=ids, expected=expected,
                  checks=normalise(result["messages"]))
    return result


def ran_to_completion(test: unittest.TestCase, result: dict, label: str) -> None:
    test.assertFalse(result["timed_out"], f"{label}: no completion in {TIMEOUT:.0f} s. "
                     f"Last host log lines: {result['lines'][-8:]}; client crashes: "
                     f"{len(result['crashes'])}, first: {result['crashes'][:2]}")


class OcarinaScenarioTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.reference = run_oot(system=False)
        cls.clean = run_oot(system=True)

    def test_reference_run_delivers_items_and_checks_chests(self):
        ref = self.reference
        ran_to_completion(self, ref, "reference")
        self.assertEqual(ref["delivered"], ref["expected"])
        self.assertTrue(ref["mido"] <= {loc for batch in ref["messages"] for m in batch
                                        for loc in m.get("locations", [])})
        self.assertNotIn("frame thrown away", " ".join(ref["lines"]))

    def test_system_run_matches_reference(self):
        ref, sysr = self.reference, self.clean
        ran_to_completion(self, sysr, "system")
        self.assertEqual(sysr["crashes"], [], "client sync task died during a clean run")
        self.assertEqual(sysr["delivered"], ref["delivered"])
        self.assertEqual(sysr["checks"], ref["checks"])
        self.assertEqual(sysr["memory"], ref["memory"], "RDRAM differs between reference and system runs")
        self.assertEqual(sysr["delivered"], sysr["expected"])
        # Read-only message frames must not pause: each changed frame pauses at most twice.
        self.assertLessEqual(sysr["pauses"], 2 * sysr["committed"] + 2, sysr["pauses"])
        self.assertGreater(sysr["frames"], sysr["committed"])

    def test_torn_write_frame_is_thrown_away_and_run_converges(self):
        ref = self.reference
        torn = run_oot(system=True, torn=True)
        ran_to_completion(self, torn, "torn")
        def count(run, text):
            return sum(text in line for line in run["lines"])

        # Warming up throws frames too (the first frames fetch unlearned pages one by one): the tear adds exactly one.
        self.assertEqual(count(torn, "frame thrown away"), count(self.clean, "frame thrown away") + 1,
                         torn["lines"][-8:])
        self.assertEqual(count(torn, "Initial Connection Made"), count(self.clean, "Initial Connection Made") + 1,
                         "the script was not reloaded after the thrown frame")
        # The thrown frame's request is answered by the reloaded script on the same connection: the client never sees EOF.
        self.assertEqual(torn["crashes"], [], "client sync task died after a thrown frame")
        self.assertEqual(torn["delivered"], ref["delivered"])
        self.assertEqual(torn["checks"], ref["checks"])
        self.assertEqual(torn["memory"], ref["memory"])


class ZeldaScenarioTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.reference = run_tloz(system=False)

    def test_system_run_matches_reference(self):
        ref = self.reference
        sysr = run_tloz(system=True)
        ran_to_completion(self, ref, "reference")
        ran_to_completion(self, sysr, "system")
        self.assertEqual(sysr["crashes"], [], "client sync task died during a clean run")
        self.assertEqual(sysr["delivered"], ref["delivered"])
        self.assertEqual(sysr["ram"], ref["ram"], "RAM differs between reference and system runs")
        self.assertEqual(sysr["wram"], ref["wram"], "WRAM differs between reference and system runs")
        self.assertEqual(sysr["delivered"], [0x01, 0x29])  # sword code, then the bomb's fake code
        self.assertEqual(sysr["ram"][SWORD], 1)
        self.assertGreater(sysr["ram"][BOMBS], 0)
        self.assertEqual(((sysr["ram"][ITEMS_HIGH] << 8) | sysr["ram"][ITEMS_LOW]), 2)
        # The client repeats its overworld LocationChecks on every reply (no server to drop them), so
        # compare the distinct messages rather than their count.
        self.assertEqual(set(map(tuple, sysr["checks"])), set(map(tuple, ref["checks"])))
        self.assertEqual({loc for c in sysr["checks"] for loc in c}, set(sysr["expected"]))
        self.assertLessEqual(sysr["pauses"], 2 * sysr["committed"] + 2, sysr["pauses"])


if __name__ == "__main__":
    unittest.main()
