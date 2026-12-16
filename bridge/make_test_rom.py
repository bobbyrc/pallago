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


FORMS = {"gb": gb_rom, "red": gb_rom, "emerald": emerald_rom, "cotm": cotm_rom, "mlss": mlss_rom, "ygo06": ygo06_rom}


if __name__ == "__main__":
    if sys.argv[1] in FORMS:
        open(sys.argv[2], "wb").write(FORMS[sys.argv[1]]())
    else:
        open(sys.argv[1], "wb").write(gba_rom())
