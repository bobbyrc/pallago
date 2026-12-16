"""Live check: Archipelago's BizHawk client picks the right game handler through pallago's bridge.

With RetroArch running the ROM made by make_test_rom.py <game> (network commands on) and
ra_bizhawk_bridge.py --rom <that rom> running, run:
  AP_SRC=/path/to/Archipelago python3 live_games.py <game>
where <game> is one of emerald, cotm, mlss, ygo06, red, mm2, mm3, cv64.

Loads Archipelago's own worlds from AP_SRC, with user data kept in a temp dir, and asks its BizHawk
client which handler claims the ROM. Then round-trips a byte through the game's RAM and checks the
synthetic ROM's counter moves. cv64 also checks that the N64 bytes read back in BizHawk's big-endian
order and that the client's own access shapes (unaligned, odd-length, guarded) work on RDRAM.
"""

import asyncio
import os
import sys
import tempfile

EXPECTED = {
    "emerald": "Pokemon Emerald",
    "cotm": "Castlevania - Circle of the Moon",
    "mlss": "Mario & Luigi Superstar Saga",
    "ygo06": "Yu-Gi-Oh! 2006",
    "red": "Pokemon Red and Blue",
    "mm2": "Mega Man 2",
    "mm3": "Mega Man 3",
    "cv64": "Castlevania 64",
}


def check(ok: bool, message: str) -> None:
    if not ok:
        raise SystemExit(f"FAILED: {message}")


def load_archipelago(ap_src: str) -> None:
    # Mirrors helper/play.py: Utils reads --nogui from argv when first imported, and caches its user paths.
    sys.path.insert(0, ap_src)
    os.chdir(ap_src)
    os.environ.setdefault("SKIP_REQUIREMENTS_UPDATE", "1")  # else Archipelago's ModuleUpdate waits on stdin for an install
    sys.argv = [sys.argv[0], "--nogui"]
    import Utils
    user_dir = tempfile.mkdtemp(prefix="live_games_")
    Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir
    import worlds  # noqa: F401  registers every world's BizHawk handler


async def check_cv64_access(ctx) -> None:
    """The ROM stores 0x11223344 at RDRAM 0x200, so these reads prove the byte order against game-written data."""
    import worlds._bizhawk as bizhawk
    (word,) = await bizhawk.read(ctx, [(0x200, 4, "RDRAM")])
    check(word == bytes.fromhex("11223344"), f"RDRAM 0x200 reads {word.hex()}, expected 11223344 (byte order)")
    (byte,) = await bizhawk.read(ctx, [(0x203, 1, "RDRAM")])
    check(byte == b"\x44", f"RDRAM 0x203 reads {byte.hex()}, expected 44")
    (half,) = await bizhawk.read(ctx, [(0x202, 2, "RDRAM")])
    check(half == b"\x33\x44", f"RDRAM 0x202 reads {half.hex()}, expected 3344")
    print("big-endian reads: ok")

    async def roundtrip(addr: int, data: bytes) -> None:
        await bizhawk.write(ctx, [(addr, list(data), "RDRAM")])
        (back,) = await bizhawk.read(ctx, [(addr, len(data), "RDRAM")])
        check(back == data, f"RDRAM {addr:#x}+{len(data)} read back {back.hex()}, wrote {data.hex()}")

    # Scratch RDRAM 0x500 up, in the access shapes the client uses: 1 byte at 3 mod 4, 2 bytes at 2 mod 4,
    # 4 aligned, 6 starting 2 mod 4 (like 0x389BDE), 224 aligned (like 0x389BE4), 7 unaligned.
    await roundtrip(0x503, b"\x5a")
    await roundtrip(0x502, b"\x12\x34")
    await roundtrip(0x504, b"\x01\x02\x03\x04")
    await roundtrip(0x542, bytes(range(10, 16)))
    await roundtrip(0x580, bytes(i % 251 for i in range(224)))
    await roundtrip(0x603, bytes(range(20, 27)))
    print("access shapes: ok")

    await roundtrip(0x610, b"\x07\x07")
    passed = await bizhawk.guarded_write(ctx, [(0x600, [1, 2], "RDRAM")], [(0x200, [0x11, 0x22, 0x33, 0x44], "RDRAM")])
    check(passed, "guarded write with a true guard did not write")
    (back,) = await bizhawk.read(ctx, [(0x600, 2, "RDRAM")])
    check(back == b"\x01\x02", f"guarded write read back {back.hex()}")
    failed = await bizhawk.guarded_write(ctx, [(0x610, [9, 9], "RDRAM")], [(0x200, [0x99], "RDRAM")])
    check(not failed, "guarded write with a false guard reported success")
    (back,) = await bizhawk.read(ctx, [(0x610, 2, "RDRAM")])
    check(back == b"\x07\x07", f"failed guard still wrote: {back.hex()}")
    print("guarded writes: ok")


async def run(game: str) -> None:
    from worlds._bizhawk.context import BizHawkClientContext
    from worlds._bizhawk.client import AutoBizHawkClientRegister
    import worlds._bizhawk as bizhawk

    ctx = BizHawkClientContext(None, None)
    check(await bizhawk.connect(ctx.bizhawk_ctx), "bridge not listening on 43055-43059")
    try:
        system = await bizhawk.get_system(ctx.bizhawk_ctx)
        handler = await AutoBizHawkClientRegister.get_handler(ctx, system)
        check(handler is not None, f"no BizHawk handler accepted the ROM (system {system})")
        check(handler.game == EXPECTED[game], f"handler is {handler.game!r}, expected {EXPECTED[game]!r}")
        print(f"system: {system}, handler: {game}")
        print("validate_rom: ok")

        if game == "red":
            addr, domain, count_addr = 0x0100, "WRAM", (0x0000, 1, "WRAM")
        elif game in ("mm2", "mm3"):
            addr, domain, count_addr = 0x0100, "RAM", (0x0000, 1, "RAM")
        elif game == "cv64":
            addr, domain, count_addr = 0x0400, "RDRAM", (0x0100, 4, "RDRAM")
        else:
            addr, domain, count_addr = 0x0200_0100, "System Bus", (0x0200_0000, 4, "System Bus")

        await bizhawk.write(ctx.bizhawk_ctx, [(addr, [0xA5], domain)])
        (back,) = await bizhawk.read(ctx.bizhawk_ctx, [(addr, 1, domain)])
        check(back == b"\xa5", f"RAM round trip read back {back!r}, expected b'\\xa5'")
        print("ram: ok")

        (first,) = await bizhawk.read(ctx.bizhawk_ctx, [count_addr])
        await asyncio.sleep(0.05)
        (second,) = await bizhawk.read(ctx.bizhawk_ctx, [count_addr])
        check(first != second, f"counter did not move between reads ({first!r} twice); is the game running?")
        print("counter moving: ok")
        if game == "cv64":
            await check_cv64_access(ctx.bizhawk_ctx)
    finally:
        bizhawk.disconnect(ctx.bizhawk_ctx)


def main(argv: list[str]) -> int:
    check(len(argv) == 2 and argv[1] in EXPECTED, f"usage: live_games.py {{{'|'.join(EXPECTED)}}}")
    ap_src = os.environ.get("AP_SRC")
    check(bool(ap_src), "set AP_SRC to the Archipelago checkout")
    load_archipelago(os.path.abspath(ap_src))
    asyncio.run(run(argv[1]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
