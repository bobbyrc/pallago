"""Drives the MMBN3 shim with the client's JSON lines, against a fake RetroArch (UDP on 127.0.0.1).

Run from this directory: python3 -m unittest -v test_mmbn3_shim
"""

import asyncio
import contextlib
import io
import json
import os
import socket
import tempfile
import unittest
from unittest import mock

import ra_mmbn3_shim as shim

EWRAM = 0x0200_0000
NAME = b"Lan".ljust(63, b"\0")
CHIP_5_CODES = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66]
ROM_GAME = "game_boy_advance,Test,crc32=1a2b3c4d"
KEY = 0x0200_19C0
INDEX = 0x0200_00AE


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def item(index: int, kind: str, **fields) -> dict:
    return {"id": index, "sender": "Pal", "type": kind, "itemName": "Thing", "itemID": 0, "subItemID": 0,
            "count": 1, "itemIndex": index, **fields}


class FakeRetroArch(asyncio.DatagramProtocol):
    """RetroArch's replies for the commands the shim sends, over EWRAM (the ROM comes from the file)."""

    def __init__(self):
        self.ewram = bytearray(0x4_0000)
        self.content = ROM_GAME  # "" = no content loaded
        self.paused = False
        self.stale_status = False  # like RetroArch, the first GET_STATUS after a toggle shows the old state
        self.writes_while_running = 0
        self.messages = []
        self.log = []  # every command, in order
        self.ignore_pause = False  # a RetroArch that never pauses
        self.poke_on_pause = None  # (addr, value) written when the game pauses, like a menu opening

    def connection_made(self, transport):
        self.transport = transport

    def datagram_received(self, data, addr):
        line = data.decode().strip()
        cmd = line.split(" ", 1)[0]
        self.log.append(cmd)
        if cmd == "PAUSE_TOGGLE":
            if not self.ignore_pause:
                self.paused, self.stale_status = not self.paused, True
                if self.paused and self.poke_on_pause:
                    self.poke(*self.poke_on_pause)
            return
        if cmd == "SHOW_MSG":
            self.messages.append(line[len("SHOW_MSG "):])
            return
        if cmd == "GET_STATUS":
            if not self.content:
                out = "GET_STATUS CONTENTLESS"
            else:
                shown = self.paused != self.stale_status
                self.stale_status = False
                out = f"GET_STATUS {'PAUSED' if shown else 'PLAYING'} {self.content}"
        elif cmd == "READ_CORE_MEMORY":
            _, a, n = line.split()
            a, n = int(a, 16), int(n)
            out = f"READ_CORE_MEMORY {a:x} " + " ".join(f"{b:02x}" for b in self.ewram[a - EWRAM:a - EWRAM + n])
        elif cmd == "WRITE_CORE_MEMORY":
            _, a, *hexbytes = line.split()
            a, data_ = int(a, 16), bytes(int(x, 16) for x in hexbytes)
            self.ewram[a - EWRAM:a - EWRAM + len(data_)] = data_
            self.writes_while_running += not self.paused
            out = f"WRITE_CORE_MEMORY {a:x} {len(data_)}"
        elif cmd == "VERSION":
            out = "VERSION 1.22.2"
        else:
            return
        self.transport.sendto(out.encode() + b"\n", addr)

    def mem(self, addr: int, n: int = 1) -> int:
        return int.from_bytes(self.ewram[addr - EWRAM:addr - EWRAM + n], "little")

    def poke(self, addr: int, value: int, n: int = 1) -> None:
        self.ewram[addr - EWRAM:addr - EWRAM + n] = value.to_bytes(n, "little")


class ShimTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        loop = asyncio.get_running_loop()
        self.fake = FakeRetroArch()
        self.fake.poke(0x0200_97F8, 0x04)  # in the game: not the title, not a battle
        self.udp, _ = await loop.create_datagram_endpoint(lambda: self.fake, local_addr=("127.0.0.1", 0))
        self.ra_port = self.udp.get_extra_info("sockname")[1]
        self.tmp = tempfile.TemporaryDirectory()
        self.rom_path = os.path.join(self.tmp.name, "rom.gba")
        rom = bytearray(0x80_0000)
        rom[0x7F_FFC0:0x7F_FFC0 + 63] = NAME
        rom[0x1_1510 + 0x20 * 5:0x1_1510 + 0x20 * 5 + 6] = bytes(CHIP_5_CODES)
        with open(self.rom_path, "wb") as f:
            f.write(rom)
        self.port = free_port()
        self.serving = asyncio.create_task(shim.serve(self.rom_path, self.ra_port, self.port))
        self.reader, self.writer = await self.connect()
        await self.ask()  # the connection is now served, so later connections are refused

    async def asyncTearDown(self):
        self.writer.close()
        self.serving.cancel()
        with contextlib.suppress(asyncio.CancelledError):
            await self.serving
        self.udp.close()
        self.tmp.cleanup()

    async def connect(self):
        for _ in range(100):  # the shim starts listening a moment after the task starts
            try:
                return await asyncio.open_connection("127.0.0.1", self.port)
            except OSError:
                await asyncio.sleep(0.01)
        raise AssertionError("the shim is not listening")

    async def send(self, items=()):
        self.writer.write(json.dumps({"items": list(items), "debug": False}).encode() + b"\n")
        await self.writer.drain()

    async def ask(self, items=()) -> dict:
        await self.send(items)
        return json.loads(await asyncio.wait_for(self.reader.readline(), 2))

    async def until(self, cond, timeout: float = 2.0):
        for _ in range(int(timeout / 0.02)):
            if cond():
                return
            await asyncio.sleep(0.02)
        self.fail("timed out waiting for the shim")

    async def test_reply_shape(self):
        self.fake.poke(EWRAM + 0x10, 0xAB)
        reply = await self.ask()
        self.assertEqual(reply["scriptVersion"], 4)
        self.assertEqual(reply["playerName"], list(NAME))
        self.assertFalse(reply["gameComplete"])
        self.assertEqual(set(reply["locations"]), {f"{EWRAM + i:x}" for i in range(0x434)})
        self.assertEqual(reply["locations"]["2000010"], 0xAB)

    async def test_game_complete_when_alpha_defeated(self):
        self.fake.poke(EWRAM + 0x433, 0x01)
        self.assertTrue((await self.ask())["gameComplete"])

    async def test_untrusted_save_is_not_complete(self):
        self.fake.poke(EWRAM + 0x1A9, 0xFF)  # canary byte: the save RAM cannot be trusted
        self.fake.poke(EWRAM + 0x433, 0x01)
        self.assertFalse((await self.ask())["gameComplete"])

    async def test_no_reply_without_content(self):
        self.fake.content = ""
        await self.send()
        with self.assertRaises(asyncio.TimeoutError):
            await asyncio.wait_for(self.reader.readline(), 0.5)
        self.fake.content = ROM_GAME
        self.assertEqual((await self.ask())["scriptVersion"], 4)

    async def test_item_only_when_itemable_and_only_once(self):
        self.fake.poke(0x0200_027A, 0x10)  # in a menu
        await self.send([item(1, "key", itemID=5, count=1, itemName="Key")])
        await asyncio.sleep(0.3)
        self.assertEqual(self.fake.mem(KEY + 5), 0)
        self.assertEqual(self.fake.mem(INDEX, 2), 0)
        self.fake.poke(0x0200_027A, 0x00)
        await self.until(lambda: self.fake.mem(KEY + 5) == 1)
        await asyncio.sleep(0.3)
        self.assertEqual(self.fake.mem(KEY + 5), 1)
        self.assertEqual(self.fake.mem(INDEX, 2), 1)
        self.assertEqual(self.fake.writes_while_running, 0)  # every write happened while paused
        self.assertFalse(self.fake.paused)  # and the game was resumed
        self.assertIn("Received Key Item Key from player Pal", self.fake.messages)

    async def test_shortcut_flag_is_set_paused_and_only_when_needed(self):
        self.fake.poke(KEY + 92, 1)  # the Cybermetro pass: opens a shortcut
        await self.ask()
        await self.until(lambda: self.fake.mem(0x0200_0032) == 0x10)  # shortcuts run after the reply
        self.assertEqual(self.fake.writes_while_running, 0)
        self.assertEqual(self.fake.log.count("PAUSE_TOGGLE"), 2)  # paused, then resumed
        await self.ask()  # the flag is already set: no write, no pause
        await asyncio.sleep(0.2)
        self.assertEqual(self.fake.log.count("PAUSE_TOGGLE"), 2)

    async def test_key_item_and_hp_memory(self):
        self.fake.poke(0x0200_18A2, 100, 2)
        await self.send([item(1, "key", itemID=5, count=2), item(2, "key", itemID=96, count=1)])
        await self.until(lambda: self.fake.mem(INDEX, 2) == 2)
        self.assertEqual(self.fake.mem(KEY + 5), 2)
        self.assertEqual(self.fake.mem(KEY + 96), 1)
        self.assertEqual(self.fake.mem(0x0200_18A2, 2), 120)

    async def test_zenny_and_frags_clamp(self):
        self.fake.poke(0x0200_18F4, 999990, 4)
        self.fake.poke(0x0200_18F8, 9990, 2)
        await self.send([item(1, "zenny", count=100), item(2, "zenny", count=-5),
                         item(3, "zenny", count=-1000000), item(4, "bugfrag", count=100)])
        await self.until(lambda: self.fake.mem(INDEX, 2) == 4)
        self.assertEqual(self.fake.mem(0x0200_18F4, 4), 0)
        self.assertEqual(self.fake.mem(0x0200_18F8, 2), 9999)

    async def test_chip_goes_to_the_slot_its_code_is_in(self):
        await self.send([item(1, "chip", itemID=5, subItemID=0x44, count=1)])
        await self.until(lambda: self.fake.mem(INDEX, 2) == 1)
        self.assertEqual(self.fake.mem(0x0200_1F60 + 0x12 * 5 + 3), 1)

    async def test_listens_on_loopback_only(self):
        port = free_port()
        with mock.patch.object(asyncio, "start_server", wraps=asyncio.start_server) as start:
            task = asyncio.create_task(shim.serve(self.rom_path, self.ra_port, port))
            await self.until(lambda: start.called)
        task.cancel()
        with contextlib.suppress(asyncio.CancelledError):
            await task
        self.assertEqual(start.call_args.args[1:], ("127.0.0.1", port))

    async def test_retroarch_socket_is_bound_to_loopback(self):
        made = []
        real = shim.RetroArch

        def capture(*args):
            made.append(real(*args))
            return made[-1]

        port = free_port()
        with mock.patch.object(shim, "RetroArch", side_effect=capture):
            task = asyncio.create_task(shim.serve(self.rom_path, self.ra_port, port))
            await self.until(lambda: made)
        task.cancel()
        with contextlib.suppress(asyncio.CancelledError):
            await task
        self.assertEqual(made[0].sock.getsockname()[0], "127.0.0.1")

    async def test_port_in_use_raises(self):
        with self.assertRaises(OSError):
            await shim.serve(self.rom_path, self.ra_port, self.port)

    async def test_second_client_is_served(self):
        reader, writer = await self.connect()
        writer.write(json.dumps({"items": [item(1, "key", itemID=5, count=1)], "debug": False}).encode() + b"\n")
        await writer.drain()
        self.assertEqual(json.loads(await asyncio.wait_for(reader.readline(), 2))["scriptVersion"], 4)
        await self.until(lambda: self.fake.mem(KEY + 5) == 1)  # the item task serves the second client's list too
        writer.close()
        self.assertEqual((await self.ask())["scriptVersion"], 4)  # the first client is still served

    async def test_items_keep_flowing_across_clients(self):
        self.fake.poke(0x0200_027A, 0x10)  # in a menu: nothing can be given yet
        await self.send([item(1, "key", itemID=5, count=1), item(2, "key", itemID=6, count=1)])
        await asyncio.sleep(0.2)
        self.writer.close()  # no client now; the item task keeps running with the last list
        self.fake.poke(0x0200_027A, 0x00)
        await self.until(lambda: self.fake.mem(KEY + 5) == 1)
        self.reader, self.writer = await self.connect()
        await self.send([item(1, "key", itemID=5, count=1), item(2, "key", itemID=6, count=1)])
        await self.until(lambda: self.fake.mem(INDEX, 2) == 2)
        await asyncio.sleep(0.3)
        self.assertEqual(self.fake.mem(KEY + 5), 1)  # each item given exactly once
        self.assertEqual(self.fake.mem(KEY + 6), 1)

    async def test_malformed_item_does_not_stop_the_item_task(self):
        bad = {"id": 1, "sender": "Pal", "type": "key", "itemName": "Key", "count": 1, "itemIndex": 1}  # no itemID
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            await self.send([bad])
            await self.until(lambda: "shim: item pass failed" in out.getvalue())
            seen = len(self.fake.log)
            await self.until(lambda: len(self.fake.log) > seen + 5)  # passes keep going after the failure
            await self.send()  # an empty list: the bad item is gone, so passes stop pausing for it
            base = self.fake.log.count("GET_STATUS")  # every item pass reads GET_STATUS first
            await self.until(lambda: self.fake.log.count("GET_STATUS") >= base + 2 and not self.fake.paused,
                             timeout=5)  # two more passes, with the game playing
        self.assertIn("shim: item pass failed: 'itemID'", out.getvalue())
        self.assertFalse(self.fake.paused)  # the failed give still resumed the game
        self.assertEqual(self.fake.mem(INDEX, 2), 0)

    async def test_no_write_when_retroarch_never_pauses(self):
        self.fake.ignore_pause = True
        await self.send([item(1, "key", itemID=5, count=1)])
        await self.until(lambda: self.fake.log.count("PAUSE_TOGGLE") >= 4)  # at least two failed passes
        self.assertNotIn("WRITE_CORE_MEMORY", self.fake.log)
        self.assertEqual(self.fake.writes_while_running, 0)
        self.assertEqual(self.fake.mem(KEY + 5), 0)
        self.assertEqual(self.fake.mem(INDEX, 2), 0)
        self.assertFalse(self.fake.paused)

    async def test_no_item_when_a_menu_opens_as_the_game_pauses(self):
        self.fake.poke_on_pause = (0x0200_027A, 0x10)  # the pause menu takes the screen
        await self.send([item(1, "key", itemID=5, count=1)])
        await self.until(lambda: self.fake.log.count("PAUSE_TOGGLE") >= 2)  # the recheck ran, paused
        await asyncio.sleep(0.2)
        self.assertEqual(self.fake.mem(KEY + 5), 0)
        self.assertEqual(self.fake.mem(INDEX, 2), 0)
        self.assertEqual(self.fake.writes_while_running, 0)
        self.assertFalse(self.fake.paused)


if __name__ == "__main__":
    unittest.main()
