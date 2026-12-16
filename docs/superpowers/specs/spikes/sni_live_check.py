"""Live check: Archipelago's own SNI client recognises a SNES game running in RetroArch through SNI.

Two steps:

  python3 sni_live_check.py make-rom <out.sfc> <out.srm>
      Writes a synthetic LoROM ROM that passes A Link to the Past's Archipelago check, plus a save-RAM
      file holding its "AP" name at SRAM $2000. Load the .sfc in RetroArch (with the .srm beside it) and
      start the core with SNI running.

  AP_SRC=/path/to/Archipelago python3 sni_live_check.py check <alttp|kdl3|sm>
      Connects to SNI at 127.0.0.1:23074, waits for the game to attach, and asks Archipelago's SNI client
      which handler claims it. Then round-trips a byte through WRAM and reads the save RAM. For alttp it
      also checks the synthetic ROM's counter moves.

Loads Archipelago's own worlds from AP_SRC, with user data kept in a temp dir.
"""

import asyncio
import hashlib
import os
import sys
import tempfile

SNI_ADDRESS = "127.0.0.1:23074"
WRAM_START = 0xF50000
SRAM_START = 0xE00000
EXPECTED = {
    "alttp": "A Link to the Past",
    "kdl3": "Kirby's Dream Land 3",
    "sm": "Super Metroid",
}

ROM_SIZE = 0x40000
HEADER = 0x7FC0
# SEI; CLC; XCE; REP #$30; LDA #$0000; TCD; INC $00; BRA back to the INC
CODE = bytes([0x78, 0x18, 0xFB, 0xC2, 0x30, 0xA9, 0x00, 0x00, 0x5B, 0xE6, 0x00, 0x80, 0xFC])
INC_AT = 9
BRA_AT = 11


def check(ok: bool, message: str) -> None:
    if not ok:
        raise SystemExit(f"FAILED: {message}")


def make_rom(rom_path: str, srm_path: str) -> None:
    # The BRA at offset 11 is 2 bytes long, so its target is 13 + signed displacement and must land on the INC.
    displacement = CODE[BRA_AT + 1]
    signed = displacement - 0x100 if displacement >= 0x80 else displacement
    check(BRA_AT + 2 + signed == INC_AT, "BRA displacement does not jump back to the INC")

    rom = bytearray(b"\xff" * ROM_SIZE)
    rom[0:len(CODE)] = CODE
    title = b"AP SYNTHETIC LTTP".ljust(21)[:21]
    rom[HEADER:HEADER + 21] = title
    rom[HEADER + 0x15] = 0x20  # map mode: LoROM
    rom[HEADER + 0x16] = 0x02  # cartridge type: ROM + RAM + battery
    rom[HEADER + 0x17] = 0x08  # ROM size: 256 KiB
    rom[HEADER + 0x18] = 0x05  # SRAM size: 32 KiB
    rom[HEADER + 0x19] = 0x01  # destination: North America
    rom[HEADER + 0x1A] = 0x01  # developer id
    rom[HEADER + 0x1B] = 0x00  # version
    for vector in (0x7FFA, 0x7FFC, 0x7FFE):  # emulation NMI, RESET, IRQ/BRK
        rom[vector:vector + 2] = b"\x00\x80"
    rom[HEADER + 0x1C:HEADER + 0x20] = b"\xff\xff\x00\x00"  # complement, then checksum, before summing
    checksum = sum(rom) & 0xFFFF
    complement = checksum ^ 0xFFFF
    rom[HEADER + 0x1C:HEADER + 0x20] = complement.to_bytes(2, "little") + checksum.to_bytes(2, "little")

    srm = bytearray(32 * 1024)
    srm[0x2000:0x2000 + 21] = b"AP" + b"SYNTHETIC0123456789"[:19]

    with open(rom_path, "wb") as f:
        f.write(rom)
    with open(srm_path, "wb") as f:
        f.write(srm)
    print(f"rom: {rom_path}")
    print(f"srm: {srm_path}")
    print(f"rom md5: {hashlib.md5(rom).hexdigest()}")


def load_archipelago(ap_src: str) -> None:
    # Mirrors helper/play.py: Utils reads --nogui from argv when first imported, and caches its user paths.
    sys.path.insert(0, ap_src)
    os.chdir(ap_src)
    os.environ.setdefault("SKIP_REQUIREMENTS_UPDATE", "1")  # else Archipelago's ModuleUpdate waits on stdin for an install
    sys.argv = [sys.argv[0], "--nogui"]
    import Utils
    user_dir = tempfile.mkdtemp(prefix="sni_live_check_")
    Utils.user_path.cached_path = Utils.home_path.cached_path = user_dir
    import worlds  # noqa: F401  registers every world's SNI handler


async def run(game: str) -> None:
    from SNIClient import SNIContext, SNESState, snes_connect, snes_read, snes_write
    from worlds.AutoSNIClient import AutoSNIClientRegister

    ctx = SNIContext(SNI_ADDRESS, None, None)
    loop = asyncio.get_running_loop()
    # snes_connect retries forever while SNI is down, so run it as a task and time out the attach ourselves.
    connect = asyncio.ensure_future(snes_connect(ctx, ctx.snes_address))
    try:
        deadline = loop.time() + 20
        while ctx.snes_state != SNESState.SNES_ATTACHED and loop.time() < deadline:
            await asyncio.sleep(0.5)
        check(ctx.snes_state == SNESState.SNES_ATTACHED,
              f"no game attached through SNI at {SNI_ADDRESS} within 20 s (state {ctx.snes_state.name})")

        handler = await AutoSNIClientRegister.get_handler(ctx)
        check(handler is not None, "no SNI handler accepted the ROM")
        check(handler.game == EXPECTED[game], f"handler is {handler.game!r}, expected {EXPECTED[game]!r}")
        print(f"handler: {game}")

        written = await snes_write(ctx, [(WRAM_START + 0x0100, bytes([0xA5]))])
        check(written, "SNI rejected the WRAM write")
        back = await snes_read(ctx, WRAM_START + 0x0100, 1)
        check(back == b"\xa5", f"WRAM round trip read back {back!r}, expected b'\\xa5'")
        print("wram write/read: ok")

        if game == "alttp":
            first = await snes_read(ctx, WRAM_START, 2)
            await asyncio.sleep(0.1)
            second = await snes_read(ctx, WRAM_START, 2)
            check(first is not None and second is not None and first != second,
                  f"counter did not move between reads ({first!r} twice); is the game running?")
            print("counter moving: ok")

            sram = await snes_read(ctx, SRAM_START + 0x2000, 2)
            check(sram == b"AP", f"save RAM name read back {sram!r}, expected b'AP'")
            print("sram read: ok")
    finally:
        connect.cancel()
        ctx.exit_event.set()
        if ctx.snes_socket is not None and not ctx.snes_socket.closed:
            await ctx.snes_socket.close()


def main(argv: list[str]) -> int:
    if len(argv) == 4 and argv[1] == "make-rom":
        make_rom(argv[2], argv[3])
        return 0

    check(len(argv) == 3 and argv[1] == "check" and argv[2] in EXPECTED,
          "usage: sni_live_check.py make-rom <out.sfc> <out.srm> | check {alttp|kdl3|sm}")
    ap_src = os.environ.get("AP_SRC")
    check(bool(ap_src), "set AP_SRC to the Archipelago checkout")
    load_archipelago(os.path.abspath(ap_src))

    async def bounded() -> None:
        try:
            await asyncio.wait_for(run(argv[2]), 60)
        except asyncio.TimeoutError:
            raise SystemExit("FAILED: the check did not finish within 60 s")

    asyncio.run(bounded())
    print("ALL OK")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
