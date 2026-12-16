"""Live check: Archipelago's BizHawk client picks the right game handler through pallago's bridge.

With RetroArch running the ROM made by make_test_rom.py <game> (network commands on) and
ra_bizhawk_bridge.py --rom <that rom> running, run:
  AP_SRC=/path/to/Archipelago python3 live_games.py <game>
where <game> is one of emerald, cotm, mlss, ygo06, red.

Loads Archipelago's own worlds from AP_SRC, with user data kept in a temp dir, and asks its BizHawk
client which handler claims the ROM. Then round-trips a byte through the game's RAM and checks the
synthetic ROM's counter moves.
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
