import os
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib

from n64_decompress import ENTRY, OUT_SIZE, ROM_SIZE, decompress

HELPER = os.path.dirname(os.path.abspath(__file__))
ARCHIPELAGO = os.path.join(HELPER, ".dev", "Archipelago")  # made by `mise run setup`; the tests run in its checkout
NATIVE_DIR = os.path.join(ARCHIPELAGO, "worlds", "oot", "data", "Decompress")
NATIVE_NAME = {"darwin": "Decompress.out", "win32": "Decompress.exe"}.get(sys.platform, "Decompress")

TABLE = 0x7430  # where the test ROM's DMA table goes
CIC_6105_CRC = 0x98BC2C86  # the native program recomputes the header CRC only for a boot code whose CRC32 is known


def crc_suffix(prefix: bytes, target: int) -> bytes:
    """Four bytes that make zlib.crc32(prefix + suffix) == target. CRC32 is affine over GF(2), so solve for them."""
    base = zlib.crc32(prefix + bytes(4))
    columns = [zlib.crc32(prefix + (1 << i).to_bytes(4, "big")) ^ base for i in range(32)]
    basis = {}  # pivot bit -> (value, which columns it combines)
    for i, value in enumerate(columns):
        mask = 1 << i
        for bit in range(31, -1, -1):
            if value >> bit & 1:
                if bit not in basis:
                    basis[bit] = (value, mask)
                    break
                value ^= basis[bit][0]
                mask ^= basis[bit][1]
    value, mask = target ^ base, 0
    for bit in range(31, -1, -1):
        if value >> bit & 1:
            value ^= basis[bit][0]
            mask ^= basis[bit][1]
    return mask.to_bytes(4, "big")


def yaz0_encode(data: bytes) -> bytes:
    """A greedy Yaz0 encoder for the tests: literals and back-references, short and long forms, overlapping copies."""
    tokens = []  # (is_literal, bytes)
    last = {}  # 3-byte key -> positions where it starts
    pos = 0
    while pos < len(data):
        best_n, best_dist = 0, 0
        if pos + 3 <= len(data):
            for p in reversed(last.get(data[pos:pos + 3], [])[-32:]):
                dist = pos - p
                if dist > 4096:
                    break
                limit = min(273, len(data) - pos)
                n = 0
                while n < limit and data[p + n] == data[pos + n]:
                    n += 1
                if n > best_n:
                    best_n, best_dist = n, dist
        if best_n >= 3:
            d = best_dist - 1
            if best_n <= 17:
                tokens.append((False, bytes([((best_n - 2) << 4) | (d >> 8), d & 0xFF])))
            else:
                tokens.append((False, bytes([d >> 8, d & 0xFF, best_n - 0x12])))
            advance = best_n
        else:
            tokens.append((True, bytes([data[pos]])))
            advance = 1
        for q in range(pos, pos + advance):
            if q + 3 <= len(data):
                last.setdefault(data[q:q + 3], []).append(q)
        pos += advance
    out = bytearray()
    for i in range(0, len(tokens), 8):
        group = tokens[i:i + 8]
        code = 0
        for bit, (is_literal, _) in enumerate(group):
            if is_literal:
                code |= 0x80 >> bit
        out.append(code)
        for _, chunk in group:
            out += chunk
    return bytes(out)


def yaz0_file(data: bytes) -> bytes:
    return b"Yaz0" + struct.pack(">I", len(data)) + bytes(8) + yaz0_encode(data)


def mixed_data(seed: int, size: int) -> bytes:
    """Random bytes mixed with runs (overlapping copies), repeats far back and a long run (the long form)."""
    rnd = random.Random(seed)
    out = bytearray()
    while len(out) < size:
        kind = rnd.randrange(4)
        if kind == 0:
            out += bytes(rnd.randrange(256) for _ in range(rnd.randrange(1, 40)))
        elif kind == 1:
            out += bytes([rnd.randrange(256)]) * rnd.randrange(3, 400)
        elif kind == 2 and len(out) > 300:
            start = rnd.randrange(len(out) - 200)
            out += out[start:start + rnd.randrange(3, 200)]
        else:
            out += bytes(rnd.randrange(256) for _ in range(rnd.randrange(1, 20)))
    return bytes(out[:size])


def build_rom() -> tuple[bytes, dict]:
    """A 32 MiB compressed ROM with a DMA table at TABLE. Returns the ROM and the expected decoded files by VROM start."""
    rom = bytearray(ROM_SIZE)
    rom[0:4] = b"\x80\x37\x12\x40"  # a .z64 header: byte 0 is 0x80, not the .v64 0x37
    rom[0x1000:0x1040] = mixed_data(1, 0x40)  # entry 1: a raw file in the header area
    phys = 0x100000
    expected = {}
    entries = [
        (0x00000000, 0x00001060, 0, 0),  # makerom pair: entry 0, the table search key
        (0x00001000, 0x00001040, 0x1000, 0),  # entry 1: a raw file (not processed by the decompressor)
    ]

    def place(payload: bytes):
        nonlocal phys
        at = phys
        rom[at:at + len(payload)] = payload
        phys = (at + len(payload) + 0xFF) & ~0xFF
        return at

    # Raw files: copied as they are.
    raw = mixed_data(2, 5000)
    p = place(raw)
    entries.append((0x00200000, 0x00200000 + len(raw), p, 0))
    expected[0x00200000] = raw
    # A Yaz0 file with a long run and matches far back.
    yaz = mixed_data(3, 20000)
    body = yaz0_file(yaz)
    p = place(body)
    entries.append((0x00210000, 0x00210000 + len(yaz), p, p + len(body)))
    expected[0x00210000] = yaz
    # A missing file.
    entries.append((0x00220000, 0x00220100, 0x300000, 0xFFFFFFFF))
    # A file whose physical start is past the 64 MiB limit: skipped, its entry left alone.
    entries.append((0x00230000, 0x00230100, 0x4000000, 0))
    # A Yaz0 file whose declared size is shorter than its stream: the last back-reference writes past it.
    overrun = mixed_data(4, 3010)
    body = yaz0_file(overrun)
    p = place(body)
    entries.append((0x00240000, 0x00240000 + 3001, p, p + len(body)))
    expected[0x00240000] = overrun[:3001]  # the first 3001 bytes; the bytes past them are checked in the native test
    # A long run of one byte: overlapping copies with distance 1 and the long form.
    run = b"\xAB" * 5000 + mixed_data(5, 300)
    body = yaz0_file(run)
    p = place(body)
    entries.append((0x00250001, 0x00250001 + len(run), p, p + len(body)))  # an unaligned VROM start
    expected[0x00250001] = run
    # A raw file at the end of the 64 MiB space.
    tail = mixed_data(6, 0x100)
    p = place(tail)
    entries.append((0x03FFFF00, 0x03FFFF00 + len(tail), p, 0))
    expected[0x03FFFF00] = tail

    # Entry 2 describes the table itself; the table holds entries 0..count-1.
    count = len(entries) + 1
    entries.insert(2, (TABLE, TABLE + ENTRY.size * count, TABLE, 0))
    for i, entry in enumerate(entries):
        ENTRY.pack_into(rom, TABLE + i * ENTRY.size, *entry)
    rom[0xFFC:0x1000] = crc_suffix(bytes(rom[0x40:0xFFC]), CIC_6105_CRC)  # makes the boot code's CIC known
    return bytes(rom), expected


def swap16(rom: bytes) -> bytes:
    data = bytearray(rom)
    data[0::2], data[1::2] = data[1::2], data[0::2]
    return bytes(data)


class Decompress(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rom, cls.expected = build_rom()
        cls.out = decompress(cls.rom)

    def test_output_is_64_MiB(self):
        self.assertEqual(len(self.out), OUT_SIZE)

    def test_decoded_files_land_at_their_vrom_start(self):
        for start_v, data in self.expected.items():
            self.assertEqual(self.out[start_v:start_v + len(data)], data, hex(start_v))

    def test_table_entries_are_rewritten_for_processed_files(self):
        self.assertEqual(ENTRY.unpack_from(self.out, TABLE + 3 * ENTRY.size),
                         (0x00200000, 0x00200000 + 5000, 0x00200000, 0))
        start_v, end_v, start_p, end_p = ENTRY.unpack_from(self.out, TABLE + 4 * ENTRY.size)
        self.assertEqual((start_v, start_p, end_p), (0x00210000, 0x00210000, 0))

    def test_missing_and_skipped_entries_are_left_alone(self):
        self.assertEqual(ENTRY.unpack_from(self.out, TABLE + 5 * ENTRY.size),
                         (0x00220000, 0x00220100, 0x300000, 0xFFFFFFFF))
        self.assertEqual(ENTRY.unpack_from(self.out, TABLE + 6 * ENTRY.size),
                         (0x00230000, 0x00230100, 0x4000000, 0))

    def test_the_table_entry_for_the_table_itself_is_kept(self):
        self.assertEqual(ENTRY.unpack_from(self.out, TABLE + 2 * ENTRY.size),
                         (TABLE, TABLE + ENTRY.size * 10, TABLE, 0))

    def test_byte_swapped_v64_input_gives_the_same_output(self):
        self.assertEqual(decompress(swap16(self.rom)), self.out)

    def test_wrong_size_raises(self):
        with self.assertRaisesRegex(ValueError, "32 MiB|bytes"):
            decompress(self.rom[:-2])

    def test_no_table_raises(self):
        with self.assertRaisesRegex(ValueError, "no DMA table"):
            decompress(bytes(ROM_SIZE))


def hostile_rom(entry=None, table_entry=None) -> bytes:
    """A ROM whose DMA table holds entries 0 to 2 and then one given entry 3, or whose entry 2 (the table) is given."""
    rom = bytearray(ROM_SIZE)
    body = yaz0_file(b"\x11" * 64)
    rom[0x100000:0x100000 + len(body)] = body
    entries = [(0, 0x1060, 0, 0), (0x1000, 0x1040, 0x1000, 0), table_entry or (TABLE, TABLE + 4 * ENTRY.size, TABLE, 0),
               entry or (0x200000, 0x200040, 0x100000, 0x100000 + len(body))]
    for i, e in enumerate(entries):
        ENTRY.pack_into(rom, TABLE + i * ENTRY.size, *e)
    return bytes(rom)


class HostileTable(unittest.TestCase):
    """A crafted DMA table is refused with ValueError before anything is written outside the 64 MiB output."""

    def test_the_well_formed_base_decodes(self):
        self.assertEqual(decompress(hostile_rom())[0x200000:0x200040], b"\x11" * 64)

    def test_negative_size_is_refused(self):
        with self.assertRaisesRegex(ValueError, "DMA entry 3"):
            decompress(hostile_rom((0x200040, 0x200000, 0x100000, 0x100100)))

    def test_compressed_file_past_the_output_is_refused(self):
        with self.assertRaisesRegex(ValueError, "DMA entry 3"):
            decompress(hostile_rom((OUT_SIZE - 0x10, OUT_SIZE + 0x1000, 0x100000, 0x100100)))

    def test_compressed_stream_past_the_input_is_refused(self):
        with self.assertRaisesRegex(ValueError, "DMA entry 3"):
            decompress(hostile_rom((0x200000, 0x200040, OUT_SIZE - 8, OUT_SIZE)))

    def test_table_larger_than_the_rom_is_refused(self):
        with self.assertRaisesRegex(ValueError, "DMA table"):
            decompress(hostile_rom(table_entry=(0, ROM_SIZE, 0, 0)))

    def test_table_ending_before_it_starts_is_refused(self):
        with self.assertRaisesRegex(ValueError, "DMA table"):
            decompress(hostile_rom(table_entry=(TABLE + 0x40, TABLE, TABLE, 0)))


def native_program(tmp: str):
    """The native Decompress program, made runnable in tmp if its exec bit is missing. Returns (path, skip reason)."""
    prog = os.path.join(NATIVE_DIR, NATIVE_NAME)
    if not os.path.isfile(prog):
        return None, f"no native program at {prog}"
    try:
        subprocess.run([prog], capture_output=True, timeout=120)  # no arguments: prints usage and exits 1
        return prog, None
    except PermissionError:
        copy = os.path.join(tmp, NATIVE_NAME)
        shutil.copy(prog, copy)
        os.chmod(copy, 0o755)
    try:
        subprocess.run([copy], capture_output=True, timeout=120)
        return copy, None
    except OSError as error:
        return None, f"the native program cannot run here: {error}"


class NativeComparison(unittest.TestCase):
    """The native Decompress program's output, byte for byte, except the header CRC at 0x10..0x17."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.prog, reason = native_program(cls.tmp.name)
        if reason:
            cls.tmp.cleanup()
            raise unittest.SkipTest(reason)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def run_native(self, rom: bytes) -> bytes:
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "in.z64")
            dst = os.path.join(d, "out.z64")
            with open(src, "wb") as f:
                f.write(rom)
            subprocess.run([self.prog, src, dst], check=True, capture_output=True, timeout=300)
            with open(dst, "rb") as f:
                return f.read()

    def test_output_matches_native_program_except_the_header_crc(self):
        rom, _ = build_rom()
        ours = decompress(rom)
        native = self.run_native(rom)
        self.assertEqual(len(ours), len(native))
        self.assertEqual(ours[:0x10] + ours[0x18:], native[:0x10] + native[0x18:])

    def test_crc_matches_native_program_and_archipelago_calculate_crc(self):
        rom, _ = build_rom()
        native = self.run_native(rom)
        self.assertNotEqual(native[0x10:0x18], bytes(8), "the native program wrote no CRC; the synthetic ROM is wrong")
        sys.path.insert(0, ARCHIPELAGO)
        try:
            from worlds.oot.crc import calculate_crc
            from worlds.oot.ntype import BigStream
        except Exception as error:  # worlds.oot needs Archipelago's own requirements to import
            self.skipTest(f"worlds.oot cannot be imported here: {error}")
        finally:
            sys.path.remove(ARCHIPELAGO)
        self.assertEqual(bytes(calculate_crc(BigStream(bytearray(decompress(rom))))), native[0x10:0x18])


if __name__ == "__main__":
    unittest.main()
