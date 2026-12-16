"""Drives the bridge with Archipelago's own BizHawk client functions against a fake RetroArch.

Needs an Archipelago checkout: AP_SRC=/path/to/Archipelago python3 -m unittest test_bridge
"""

import asyncio
import importlib.util
import os
import socket
import unittest

import make_test_rom
import ra_bizhawk_bridge as rb


def load_ap_bizhawk():
    # Load worlds/_bizhawk/__init__.py by path: importing the worlds package would load every game.
    path = os.path.join(os.environ["AP_SRC"], "worlds", "_bizhawk", "__init__.py")
    spec = importlib.util.spec_from_file_location("ap_bizhawk", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


class FakeRetroArch(asyncio.DatagramProtocol):
    """Speaks the RetroArch network command replies the bridge relies on, over a flat GBA bus."""

    def __init__(self):
        self.mem = bytearray(0x1000_0000)
        self.content = "game_boy_advance,Test,crc32=1a2b3c4d"  # "" = no content loaded
        self.paused = False
        self.stale_status = False  # like RetroArch, the first GET_STATUS after a toggle shows the old state
        self.writes_while_running = 0
        self.log = []  # every command received, in order

    def connection_made(self, transport):
        self.transport = transport

    def datagram_received(self, data, addr):
        cmd, *args = data.decode().split()
        self.log.append(cmd)
        if cmd == "PAUSE_TOGGLE":
            self.paused, self.stale_status = not self.paused, True
            return
        if cmd == "GET_STATUS":
            shown = self.paused != self.stale_status
            self.stale_status = False
            out = f"GET_STATUS {'PAUSED' if shown else 'PLAYING'} {self.content}" if self.content else "GET_STATUS CONTENTLESS"
        elif cmd == "READ_CORE_MEMORY":
            a, n = int(args[0], 16), int(args[1])
            if 0x0801_0000 <= a < 0x0A00_0000:  # past the end of a 64 KiB ROM
                out = f"READ_CORE_MEMORY {a:x} -1 no descriptor for address"
            else:
                out = f"READ_CORE_MEMORY {a:x} " + " ".join(f"{b:02x}" for b in self.mem[a:a + n])
        elif cmd == "WRITE_CORE_MEMORY":
            a, data = int(args[0], 16), bytes(int(x, 16) for x in args[1:])
            if a >= 0x0800_0000:
                out = f"WRITE_CORE_MEMORY {a:x} -1 descriptor data is readonly"
            else:
                self.mem[a:a + len(data)] = data
                self.writes_while_running += not self.paused
                out = f"WRITE_CORE_MEMORY {a:x} {len(data)}"
        else:
            return
        self.transport.sendto(out.encode() + b"\n", addr)


class BridgeTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.bh = load_ap_bizhawk()
        loop = asyncio.get_running_loop()
        self.fake = FakeRetroArch()
        self.udp, _ = await loop.create_datagram_endpoint(lambda: self.fake, local_addr=("127.0.0.1", 0))
        self.ra_port = self.udp.get_extra_info("sockname")[1]
        self.server = await asyncio.start_server(
            rb.Bridge(rb.RetroArch("127.0.0.1", self.ra_port)).serve_client, "127.0.0.1", 43055)
        self.ctx = self.bh.BizHawkContext()
        self.assertTrue(await self.bh.connect(self.ctx))

    async def asyncTearDown(self):
        self.bh.disconnect(self.ctx)
        self.server.close()
        await self.server.wait_closed()
        self.udp.close()

    async def use_rom(self, rom: bytes | None):
        """Restarts the bridge with a ROM file loaded, the way main() does with --rom."""
        self.bh.disconnect(self.ctx)
        self.server.close()
        await self.server.wait_closed()
        self.server = await asyncio.start_server(
            rb.Bridge(rb.RetroArch("127.0.0.1", self.ra_port), rom).serve_client, "127.0.0.1", 43055)
        self.ctx = self.bh.BizHawkContext()
        self.assertTrue(await self.bh.connect(self.ctx))

    async def test_handshake(self):
        self.assertEqual(await self.bh.get_script_version(self.ctx), 1)
        await self.bh.ping(self.ctx)
        self.assertEqual(await self.bh.get_system(self.ctx), "GBA")
        self.assertEqual(await self.bh.get_hash(self.ctx), "1A2B3C4D")

    async def test_rom_and_bus_reads_map_domains(self):
        self.fake.mem[0x0800_0108:0x0800_0108 + 4] = b"poke"
        self.fake.mem[0x0200_0010:0x0200_0012] = b"\x12\x34"
        rom, bus, ewram = await self.bh.read(self.ctx, [(0x108, 4, "ROM"), (0x0200_0010, 2, "System Bus"),
                                                        (0x10, 2, "EWRAM")])
        self.assertEqual((rom, bus, ewram), (b"poke", b"\x12\x34", b"\x12\x34"))

    async def test_unmapped_read_is_zeros_like_bizhawk(self):
        (data,) = await self.bh.read(self.ctx, [(0x7F_FF00, 12, "ROM")])
        self.assertEqual(data, bytes(12))

    async def test_large_read_is_chunked(self):
        self.fake.mem[0x0200_0000:0x0200_0000 + 1000] = bytes(i % 251 for i in range(1000))
        (data,) = await self.bh.read(self.ctx, [(0x0200_0000, 1000, "System Bus")])
        self.assertEqual(data, bytes(i % 251 for i in range(1000)))

    async def test_guarded_write(self):
        self.fake.mem[0x0300_0000] = 7
        ok = await self.bh.guarded_write(self.ctx, [(0x0300_0004, [1, 2], "System Bus")],
                                         [(0x0300_0000, [7], "System Bus")])
        self.assertTrue(ok)
        self.assertEqual(self.fake.mem[0x0300_0004:0x0300_0006], b"\x01\x02")
        ok = await self.bh.guarded_write(self.ctx, [(0x0300_0004, [9, 9], "System Bus")],
                                         [(0x0300_0000, [8], "System Bus")])
        self.assertFalse(ok)
        self.assertEqual(self.fake.mem[0x0300_0004:0x0300_0006], b"\x01\x02")  # untouched
        self.assertEqual(self.fake.writes_while_running, 0)  # the guarded write happened while paused
        self.assertFalse(self.fake.paused)  # and the game was resumed

    async def test_plain_write_does_not_pause(self):
        await self.bh.write(self.ctx, [(0x0200_0000, [5], "System Bus")])
        self.assertEqual((self.fake.mem[0x0200_0000], self.fake.writes_while_running), (5, 1))

    async def test_rom_write_is_connector_error(self):
        with self.assertRaises(ExceptionGroup):
            await self.bh.write(self.ctx, [(0, [1], "ROM")])

    async def test_read_after_write_in_one_batch_is_rejected(self):
        with self.assertRaises(ExceptionGroup):
            await self.bh.send_requests(self.ctx, [
                {"type": "WRITE", "address": 0x0200_0000, "value": "AQ==", "domain": "System Bus"},
                {"type": "READ", "address": 0x0200_0000, "size": 1, "domain": "System Bus"},
            ])

    async def test_guarded_read_fails_closed(self):
        res = await self.bh.guarded_read(self.ctx, [(0x0200_0000, 4, "System Bus")],
                                         [(0x0300_0000, [0xFF], "System Bus")])
        self.assertIsNone(res)

    async def test_unknown_domain_is_connector_error(self):
        with self.assertRaises(ExceptionGroup):
            await self.bh.read(self.ctx, [(0, 1, "VRAM")])

    async def test_no_content_drops_connection(self):
        self.fake.content = ""
        with self.assertRaises(self.bh.RequestFailedError):
            await self.bh.ping(self.ctx)

    async def test_game_boy_system_and_wram(self):
        self.fake.content = "game_boy,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.assertEqual(await self.bh.get_system(self.ctx), "GB")
        self.fake.mem[0xC000 + 0x1A84:0xC000 + 0x1A86] = b"\x12\x34"
        (data,) = await self.bh.read(self.ctx, [(0x1A84, 2, "WRAM")])
        self.assertEqual(data, b"\x12\x34")
        await self.bh.write(self.ctx, [(0x10, [5], "WRAM")])
        self.assertEqual(self.fake.mem[0xC010], 5)

    async def test_rom_from_file_is_read_without_retroarch(self):
        self.fake.content = "game_boy,Test,crc32=1a2b3c4d"
        rom = make_test_rom.gb_rom()
        await self.use_rom(rom)
        self.fake.log.clear()
        (name,) = await self.bh.read(self.ctx, [(0xFFDB, 21, "ROM")])
        self.assertEqual(name, b"ARCHIPELAGO-SEED-NAME")
        self.assertNotIn("READ_CORE_MEMORY", self.fake.log)

    async def test_rom_read_past_end_is_zeros(self):
        self.fake.content = "game_boy,Test,crc32=1a2b3c4d"
        rom = make_test_rom.gb_rom()
        await self.use_rom(rom)
        (data,) = await self.bh.read(self.ctx, [(0xFFF8, 16, "ROM")])
        self.assertEqual(data, rom[0xFFF8:] + bytes(8))

    async def test_rom_write_from_file_is_error_and_changes_nothing(self):
        self.fake.content = "game_boy,Test,crc32=1a2b3c4d"
        rom = make_test_rom.gb_rom()
        await self.use_rom(rom)
        self.fake.log.clear()
        with self.assertRaises(ExceptionGroup):
            await self.bh.write(self.ctx, [(0x134, [0x41], "ROM")])
        self.assertNotIn("WRITE_CORE_MEMORY", self.fake.log)
        (name,) = await self.bh.read(self.ctx, [(0x134, 11, "ROM")])
        self.assertEqual(name, b"POKEMON RED")

    async def test_guard_on_rom_file_gates_wram_write(self):
        self.fake.content = "game_boy,Test,crc32=1a2b3c4d"
        await self.use_rom(make_test_rom.gb_rom())
        ok = await self.bh.guarded_write(self.ctx, [(0x20, [1, 2], "WRAM")],
                                         [(0xFFDB, list(b"ARCHIPELAGO"), "ROM")])
        self.assertTrue(ok)
        self.assertEqual(self.fake.mem[0xC020:0xC022], b"\x01\x02")
        ok = await self.bh.guarded_write(self.ctx, [(0x20, [9, 9], "WRAM")],
                                         [(0xFFDB, list(b"NOPE"), "ROM")])
        self.assertFalse(ok)
        self.assertEqual(self.fake.mem[0xC020:0xC022], b"\x01\x02")  # untouched


class UnreachableRetroArchTest(unittest.IsolatedAsyncioTestCase):
    async def test_no_listener_is_retroarch_error_twice(self):
        # Windows reports ICMP port-unreachable as ConnectionResetError; elsewhere this is a timeout.
        probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
        probe.close()
        ra = rb.RetroArch("127.0.0.1", port)
        self.addCleanup(ra.sock.close)
        for _ in range(2):
            with self.assertRaises(rb.RetroArchError):
                await ra.send(["GET_STATUS"], timeout=0.5)


if __name__ == "__main__":
    unittest.main()
