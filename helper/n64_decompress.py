"""Pure-Python Ocarina of Time ROM decompressor.

Turns a 32 MiB compressed Ocarina of Time ROM into the 64 MiB ROM that Archipelago's native Decompress program
writes, so pallago needs no bundled native program. The one byte range that differs is the header CRC (0x10..0x17),
which the native program recomputes and which we leave alone.
"""

import struct

ROM_SIZE = 0x2000000  # the compressed ROM
OUT_SIZE = 0x4000000  # the decompressed ROM
TABLE_SEARCH_START = 0x1060  # the DMA table comes after the makerom header, at word 1048
MAKEROM_PAIR = b"\x00\x00\x00\x00\x00\x00\x10\x60"  # a zero word, then the makerom word 0x00001060
ENTRY = struct.Struct(">4I")  # startV, endV, startP, endP
# Slack past OUT_SIZE: the last back-reference of a file may write past its declared size, and past the ROM's end.
_MARGIN = 0x200
assert _MARGIN > 0x111  # the longest back-reference


def decompress(rom: bytes) -> bytes:
    """The 64 MiB decompressed ROM from a 32 MiB compressed Ocarina of Time ROM (big-endian .z64 order, or the
    16-bit byte-swapped .v64 order, which is first swapped back). Raises ValueError with a plain message when the
    input is not 32 MiB or has no DMA table."""
    if len(rom) != ROM_SIZE:
        raise ValueError(f"not an Ocarina of Time ROM: expected {ROM_SIZE} bytes, got {len(rom)}")
    data = bytearray(rom)
    if data[0] == 0x37:  # .v64: every 16-bit pair is byte-swapped
        data[0::2], data[1::2] = data[1::2], data[0::2]
    # The native program reads past 32 MiB as zeros (its buffer is 64 MiB and only 32 MiB is read).
    data += bytes(OUT_SIZE - ROM_SIZE)

    tab = _find_table(data)
    table_start, table_end, _, _ = ENTRY.unpack_from(data, tab + 2 * ENTRY.size)  # entry 2 describes the table itself
    count = (table_end - table_start) // ENTRY.size
    if table_end > ROM_SIZE or count < 3 or tab + count * ENTRY.size > ROM_SIZE:
        raise ValueError("the DMA table runs past the end of the ROM, or ends before it starts")

    out = bytearray(OUT_SIZE + _MARGIN)
    out[:table_end] = data[:table_end]
    try:
        for i in range(3, count):
            start_v, end_v, start_p, end_p = ENTRY.unpack_from(data, tab + i * ENTRY.size)
            size = end_v - start_v
            if start_p >= OUT_SIZE or end_p == 0xFFFFFFFF:  # no file: its slot is left as it was
                continue
            # A file ends inside the 64 MiB output, so a back-reference (at most 0x111 bytes) overruns into _MARGIN only.
            if size < 0 or start_v + size > OUT_SIZE or start_p + (size if end_p == 0 else 0x10) > OUT_SIZE:
                raise ValueError(f"DMA entry {i} runs past the ROM")
            if end_p == 0:
                out[start_v:start_v + size] = data[start_p:start_p + size]
            else:
                _yaz0(data, start_p + 0x10, out, start_v, size)
            ENTRY.pack_into(out, tab + i * ENTRY.size, start_v, end_v, start_v, 0)
    except IndexError:
        raise ValueError("compressed data runs past the end of the ROM") from None
    return bytes(out[:OUT_SIZE])


def _find_table(data: bytearray) -> int:
    pos = TABLE_SEARCH_START
    while True:
        at = data.find(MAKEROM_PAIR, pos)
        if at < 0:
            raise ValueError("no DMA table found: this is not an Ocarina of Time ROM")
        if at % 4 == 0:
            return at
        pos = at + 1


def _yaz0(src: bytearray, sp: int, out: bytearray, dp: int, size: int) -> None:
    """Decode a Yaz0 stream starting at src[sp] into out[dp:], stopping once size bytes are written. Like the native
    program, it stops only between tokens, so the last back-reference may write a few bytes past size."""
    end = dp + size
    while dp < end:
        code = src[sp]
        sp += 1
        mask = 0x80
        while mask and dp < end:
            if code & mask:  # literal
                out[dp] = src[sp]
                sp += 1
                dp += 1
            else:  # back-reference: copy n bytes from dist back, one at a time (the copy may overlap itself)
                b1 = src[sp]
                dist = ((b1 & 0xF) << 8 | src[sp + 1]) + 1
                sp += 2
                n = b1 >> 4
                if n:
                    n += 2
                else:
                    n = src[sp] + 0x12
                    sp += 1
                s = dp - dist
                if s < 0:
                    raise ValueError("a compressed back-reference points before the start of the file")
                if dist >= n:
                    out[dp:dp + n] = out[s:s + n]
                else:  # the copy repeats the last dist bytes
                    out[dp:dp + n] = (out[s:dp] * (n // dist + 1))[:n]
                dp += n
            mask >>= 1
