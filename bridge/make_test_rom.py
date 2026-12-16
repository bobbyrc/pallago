"""Writes test ROMs that need no commercial game.

Default: a 64 KiB GBA ROM that counts forever in EWRAM, with Emerald's ROM-name marker at 0x108.
Usage: python3 make_test_rom.py out.gba
       python3 make_test_rom.py gb out.gb   (64 KiB Game Boy ROM with a valid header, counting in WRAM 0xC000)
       python3 make_test_rom.py <game> out   where <game> is one of:
         emerald  GBA, Pokemon Emerald's name marker ("pokemon emerald version / AP 5") at 0x108
         cotm     GBA, 8 MiB, Castlevania - Circle of the Moon's title and Archipelago identifier
         mlss     GBA, 14 MiB, Mario & Luigi Superstar Saga's title and slot name at 0xDF0000
         ygo06    GBA, Yu-Gi-Oh! 2006's title and slot name at 0x30
         red      Game Boy, Pokemon Red's title and seed name (same bytes as "gb")
         mm2      NES, Mega Man 2's name and world version marker (256 KiB MMC1, counting at RAM $00)
         mm3      NES, Mega Man 3's name and world version marker (same counter as mm2)
         cv64     N64, 12 MiB big-endian, Castlevania 64's name and patch marker, counting at RDRAM 0x100
"""

import struct
import sys

NINTENDO_LOGO = bytes.fromhex("CE ED 66 66 CC 0D 00 0B 03 73 00 83 00 0C 00 0D 00 08 11 1F 88 89 00 0E "
                              "DC CC 6E E6 DD DD D9 99 BB BB 67 63 6E 0E EC CC DD DC 99 9F BB B9 33 3E")


def gba_rom() -> bytes:
    rom = bytearray(0x10000)
    rom[0:4] = struct.pack("<I", 0xEA00002E)  # b 0xC0, past the header
    rom[0xA0:0xAC] = b"BRIDGETEST\0\0"
    rom[0xAC:0xB0] = b"BTST"
    rom[0xB0:0xB2] = b"01"
    rom[0xB2] = 0x96
    rom[0xBD] = (-(sum(rom[0xA0:0xBD]) + 0x19)) & 0xFF  # header complement check
    # Count forever into EWRAM 0x02000000, so a live check can tell whether the CPU ran between two reads.
    rom[0xC0:0xD4] = struct.pack("<5I",
                                 0xE3A00402,  # mov r0, #0x02000000
                                 0xE3A01000,  # mov r1, #0
                                 0xE2811001,  # loop: add r1, r1, #1
                                 0xE5801000,  # str r1, [r0]
                                 0xEAFFFFFC)  # b loop
    rom[0x108:0x108 + 23] = b"pokemon emerald version"  # where the Emerald client reads the ROM name
    return bytes(rom)


def gb_rom() -> bytes:
    rom = bytearray(0x10000)
    rom[0x100:0x104] = bytes([0x00, 0xC3, 0x50, 0x01])  # nop; jp 0x0150
    rom[0x104:0x134] = NINTENDO_LOGO
    rom[0x134:0x144] = b"POKEMON RED".ljust(16, b"\0")  # title
    rom[0x147] = 0x01  # MBC1, needed for 64 KiB
    rom[0x148] = 0x01  # 64 KiB
    rom[0x149] = 0x00  # no RAM
    x = 0
    for i in range(0x134, 0x14D):  # header checksum
        x = (x - rom[i] - 1) & 0xFF
    rom[0x14D] = x
    # ld hl,0xC000; loop: inc (hl); jr loop. Counts forever in WRAM so a live check can see the CPU run.
    rom[0x150:0x156] = bytes([0x21, 0x00, 0xC0, 0x34, 0x18, 0xFD])
    # The bank-3 offsets the Red/Blue client reads, with recognisable bytes.
    rom[0xFFDB:0xFFDB + 21] = b"ARCHIPELAGO-SEED-NAME"
    rom[0xFFC6:0xFFC6 + 21] = b"BRIDGETEST".ljust(21, b"\0")
    return bytes(rom)


def gba_variant(size: int, writes: dict[int, bytes]) -> bytes:
    """gba_rom() grown to size, with the given bytes replaced and the header complement (over the title) redone."""
    rom = bytearray(gba_rom()) + bytearray(size - 0x10000)
    for offset, data in writes.items():
        rom[offset:offset + len(data)] = data
    rom[0xBD] = (-(sum(rom[0xA0:0xBD]) + 0x19)) & 0xFF  # header complement check, as gba_rom() does
    return bytes(rom)


def emerald_rom() -> bytes:
    return gba_variant(0x10000, {0x108: b"pokemon emerald version / AP 5".ljust(32, b"\0")})


def cotm_rom() -> bytes:
    return gba_variant(0x800000, {0xA0: b"DRACULA AGB1", 0x7FFF00: b"ARCHIPELAG03", 0x7FFF10: b"0123456789abcdef"})


def mlss_rom() -> bytes:
    return gba_variant(0xE00000, {0xA0: b"MARIO&LUIGIUA8", 0xDF0000: b"Bridge"})


def ygo06_rom() -> bytes:
    return gba_variant(0x10000, {0xA0: b"YUGIOHWCT06\0", 0x30: b"Bridge".ljust(32, b"\0")})


def nes_rom(marks: dict[int, bytes]) -> bytes:
    """256 KiB MMC1 iNES ROM, CHR RAM, counting forever at RAM $00; marks are PRG ROM offsets."""
    prg = bytearray(0x40000)
    last = len(prg) - 0x4000  # the $C000 bank, which MMC1 fixes there at power-on
    code = bytes([0x78, 0xD8, 0xA2, 0xFF, 0x9A, 0xE6, 0x00, 0x4C, 0x05, 0xC0, 0x40])  # sei cld ldx #$ff txs; loop: inc $00; jmp loop; rti
    prg[last:last + len(code)] = code
    prg[-6:] = struct.pack("<3H", 0xC00A, 0xC000, 0xC00A)  # NMI, RESET, IRQ
    for off, b in marks.items():
        prg[off:off + len(b)] = b
    return b"NES\x1a" + bytes([len(prg) // 0x4000, 0, 0x10, 0]) + bytes(8) + bytes(prg)


def mm2_rom() -> bytes:  # name and world_version (worlds/mm2/archipelago.json 0.3.3) where validate_rom reads them
    return nes_rom({0x3FFB0: b"MM2", 0x3FFC8: bytes([0, 3, 3])})


def mm3_rom() -> bytes:  # worlds/mm3/archipelago.json 0.1.8
    return nes_rom({0x3F320: b"MM3", 0x3F33C: bytes([0, 1, 8])})


def cv64_rom() -> bytes:
    """12 MiB big-endian .z64 with Castlevania 64's name and patch marker. It sets the video interrupt line (the
    core's built-in boot leaves VI_V_INTR at 1023, so no frame would ever end), stores 0x11223344 at RDRAM 0x200
    so a check can see the byte order, then counts forever at RDRAM 0x100. The code sits at 0x40 and at the entry
    point 0x1000, where the core's built-in boot jumps."""
    rom = bytearray(0xC00000)
    rom[0:4] = bytes.fromhex("80371240")
    rom[8:12] = bytes.fromhex("80000400")
    rom[0x20:0x34] = b"CASTLEVANIA".ljust(20)
    rom[0x3B:0x3F] = b"NNDE"
    code = bytes.fromhex("3C0CA440 240D020D AD8D0018 240D0002 AD8D000C 3C08A000 24090000 3C0B1122 "
                         "356B3344 AD0B0200 25290001 AD090100 1000FFFD 00000000".replace(" ", ""))
    rom[0x40:0x40 + len(code)] = code
    rom[0x1000:0x1000 + len(code)] = code
    rom[0xBFBFD0:0xBFBFDC] = b"ARCHIPELAGO1"
    return bytes(rom)


FORMS = {"gb": gb_rom, "red": gb_rom, "emerald": emerald_rom, "cotm": cotm_rom, "mlss": mlss_rom, "ygo06": ygo06_rom,
         "mm2": mm2_rom, "mm3": mm3_rom, "cv64": cv64_rom}


if __name__ == "__main__":
    if sys.argv[1] in FORMS:
        open(sys.argv[2], "wb").write(FORMS[sys.argv[1]]())
    else:
        open(sys.argv[1], "wb").write(gba_rom())
