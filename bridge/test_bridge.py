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


def ines(prg: bytes, flags6: int = 0, trainer: bytes = b"") -> bytes:
    """An iNES 1.0 file: 16-byte header, optional 512-byte trainer, then the PRG ROM."""
    return b"NES\x1a" + bytes([len(prg) // 0x4000, 0, flags6]) + bytes(9) + trainer + prg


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

    async def test_nes_system_and_ram(self):
        self.fake.content = "nes,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.assertEqual(await self.bh.get_system(self.ctx), "NES")
        self.fake.mem[0x10:0x12] = b"\x12\x34"
        (data,) = await self.bh.read(self.ctx, [(0x10, 2, "RAM")])
        self.assertEqual(data, b"\x12\x34")
        await self.bh.write(self.ctx, [(0x20, [5], "RAM")])
        self.assertEqual(self.fake.mem[0x20], 5)

    async def test_nes_wram_is_battery_ram_at_6000(self):
        self.fake.content = "nes,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.fake.mem[0x6102:0x6104] = b"\x12\x34"
        (data,) = await self.bh.read(self.ctx, [(0x102, 2, "WRAM")])
        self.assertEqual(data, b"\x12\x34")

    async def test_nes_prg_rom_is_read_from_file_after_header(self):
        self.fake.content = "nes,Test,crc32=1a2b3c4d"
        await self.use_rom(ines(b"PRG!" + bytes(0x3FFC)))
        (data,) = await self.bh.read(self.ctx, [(0, 4, "PRG ROM")])
        self.assertEqual(data, b"PRG!")

    async def test_nes_prg_rom_skips_trainer(self):
        self.fake.content = "nes,Test,crc32=1a2b3c4d"
        await self.use_rom(ines(b"PRG!" + bytes(0x3FFC), flags6=4, trainer=bytes([0xEE]) * 512))
        (data,) = await self.bh.read(self.ctx, [(0, 4, "PRG ROM")])
        self.assertEqual(data, b"PRG!")

    async def test_nes_memory_sizes(self):
        self.fake.content = "nes,Test,crc32=1a2b3c4d"
        rom = ines(bytes(0x4000))
        await self.use_rom(rom)
        self.fake.log.clear()
        self.assertEqual(await self.bh.get_memory_size(self.ctx, "PRG ROM"), 0x4000)
        self.assertEqual(await self.bh.get_memory_size(self.ctx, "ROM"), len(rom))
        self.assertNotIn("MEMORY_SIZE", self.fake.log)  # answered by the bridge, not RetroArch
        with self.assertRaises(ExceptionGroup):
            await self.bh.get_memory_size(self.ctx, "RAM")

    async def test_n64_rdram_reads_are_big_endian(self):
        self.fake.content = "nintendo_64,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.assertEqual(await self.bh.get_system(self.ctx), "N64")
        self.fake.mem[0x200:0x204] = bytes.fromhex("44332211")  # core order of the word 0x11223344 at 0x200
        (word,) = await self.bh.read(self.ctx, [(0x200, 4, "RDRAM")])
        self.assertEqual(word, bytes.fromhex("11223344"))
        (byte,) = await self.bh.read(self.ctx, [(0x201, 1, "RDRAM")])
        self.assertEqual(byte, b"\x22")
        (half,) = await self.bh.read(self.ctx, [(0x202, 2, "RDRAM")])
        self.assertEqual(half, b"\x33\x44")
        for i, b in enumerate(b"\xAA\xBB"):  # BizHawk 0x1FE, 0x1FF, in the word before
            self.fake.mem[(0x1FE + i) ^ 3] = b
        (crossing,) = await self.bh.read(self.ctx, [(0x1FE, 6, "RDRAM")])
        self.assertEqual(crossing, b"\xAA\xBB\x11\x22\x33\x44")

    async def test_n64_rdram_writes_land_in_core_order(self):
        self.fake.content = "nintendo_64,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        cases = [(0x301, [0x5A]), (0x402, [0xAB, 0xCD]), (0x500, [1, 2, 3, 4]), (0x301, [1, 2, 3, 4, 5, 6, 7])]
        for addr, values in cases:
            with self.subTest(addr=hex(addr), size=len(values)):
                await self.bh.write(self.ctx, [(addr, values, "RDRAM")])
                for i, v in enumerate(values):
                    self.assertEqual(self.fake.mem[(addr + i) ^ 3], v)
                (back,) = await self.bh.read(self.ctx, [(addr, len(values), "RDRAM")])
                self.assertEqual(back, bytes(values))

    async def test_n64_guard_on_rdram_gates_write(self):
        self.fake.content = "nintendo_64,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.fake.mem[0x200:0x204] = bytes.fromhex("44332211")
        ok = await self.bh.guarded_write(self.ctx, [(0x600, [1, 2], "RDRAM")],
                                         [(0x200, [0x11, 0x22, 0x33, 0x44], "RDRAM")])
        self.assertTrue(ok)
        (back,) = await self.bh.read(self.ctx, [(0x600, 2, "RDRAM")])
        self.assertEqual(back, b"\x01\x02")
        ok = await self.bh.guarded_write(self.ctx, [(0x610, [9, 9], "RDRAM")], [(0x200, [0x99], "RDRAM")])
        self.assertFalse(ok)
        (back,) = await self.bh.read(self.ctx, [(0x610, 2, "RDRAM")])
        self.assertEqual(back, b"\x00\x00")  # untouched

    async def test_n64_rdram_large_write_crosses_chunks(self):
        self.fake.content = "nintendo_64,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        data = bytes(i % 251 for i in range(2500))
        self.fake.log.clear()
        await self.bh.write(self.ctx, [(0x1002, list(data), "RDRAM")])
        self.assertGreater(self.fake.log.count("WRITE_CORE_MEMORY"), 2, "2500 bytes must split into several commands")
        for a in range(0x1002, 0x1002 + len(data)):
            self.assertEqual(self.fake.mem[a ^ 3], data[a - 0x1002], hex(a))
        (back,) = await self.bh.read(self.ctx, [(0x1002, len(data), "RDRAM")])
        self.assertEqual(back, data)

    async def test_n64_rdram_large_read_crosses_chunks(self):
        self.fake.content = "nintendo_64,Test,crc32=1a2b3c4d"
        await self.use_rom(None)
        self.fake.mem[0x2000:0x2800] = bytes(i % 241 for i in range(0x800))  # core order
        self.fake.log.clear()
        (value,) = await self.bh.read(self.ctx, [(0x2001, 1500, "RDRAM")])
        self.assertGreater(self.fake.log.count("READ_CORE_MEMORY"), 1, "1500 bytes must split into several commands")
        self.assertEqual(value, bytes(self.fake.mem[a ^ 3] for a in range(0x2001, 0x2001 + 1500)))


class SwapAndFileTest(unittest.TestCase):
    def test_swapped_writes_whole_words_merge_into_one_run(self):
        self.assertEqual(rb.swapped_writes(0x400, bytes(range(1, 9))), [(0x400, bytes([4, 3, 2, 1, 8, 7, 6, 5]))])

    def test_swapped_writes_unaligned_head_and_tail(self):
        self.assertEqual(rb.swapped_writes(0x301, bytes(range(1, 8))),
                         [(0x300, bytes([3, 2, 1])), (0x304, bytes([7, 6, 5, 4]))])

    def test_swapped_writes_single_byte(self):
        self.assertEqual(rb.swapped_writes(0x303, b"\x09"), [(0x300, b"\x09")])

    def test_nes_prg_skips_header_and_trainer(self):
        prg = b"PRG!" + bytes(0x3FFC)
        self.assertEqual(rb.nes_prg(ines(prg)), prg)
        self.assertEqual(rb.nes_prg(ines(prg, flags6=4, trainer=bytes(512))), prg)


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


class RetroArchSocketTest(unittest.IsolatedAsyncioTestCase):
    """Only RetroArch may answer: the socket listens on loopback and takes replies from RetroArch's address alone."""

    async def test_socket_is_bound_to_loopback(self):
        ra = rb.RetroArch("127.0.0.1", 55355)
        self.addCleanup(ra.sock.close)
        self.assertEqual(ra.sock.getsockname()[0], "127.0.0.1")

    async def test_datagram_from_another_source_is_ignored(self):
        loop = asyncio.get_running_loop()

        class SlowRetroArch(asyncio.DatagramProtocol):
            def connection_made(self, transport):
                self.transport = transport

            def datagram_received(self, data, addr):
                reply = b"GET_STATUS PLAYING game_boy_advance,Real,crc32=1\n"
                loop.call_later(0.2, self.transport.sendto, reply, addr)  # late, so the forged reply arrives first

        real, _ = await loop.create_datagram_endpoint(SlowRetroArch, local_addr=("127.0.0.1", 0))
        self.addCleanup(real.close)
        ra = rb.RetroArch("127.0.0.1", real.get_extra_info("sockname")[1])
        self.addCleanup(ra.sock.close)
        impostor = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.addCleanup(impostor.close)
        impostor.bind(("127.0.0.1", 0))

        pending = asyncio.ensure_future(ra.send(["GET_STATUS"]))
        await asyncio.sleep(0.05)
        impostor.sendto(b"GET_STATUS PLAYING game_boy_advance,Forged,crc32=2\n", ("127.0.0.1", ra.sock.getsockname()[1]))
        self.assertEqual(await pending, ["GET_STATUS PLAYING game_boy_advance,Real,crc32=1"])


if __name__ == "__main__":
    unittest.main()
