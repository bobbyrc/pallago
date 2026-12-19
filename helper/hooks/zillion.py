"""Zillion: its own client, and the /sms command once RetroArch answers."""

import asyncio
import threading

from hooks import RETROARCH_COMMANDS, wait_for_retroarch


def send_sms(ctx, loop, address: tuple[str, int]) -> None:
    """Types the Zillion client's /sms command for the player, once RetroArch answers."""
    wait_for_retroarch(address)
    loop.call_soon_threadsafe(ctx.command_processor(ctx), "/sms")


def start(argv: list[str], rom: str) -> None:
    # Mirrors worlds/zillion/client.py's main(), minus its patching (pallago already patched) and its print of the
    # arguments, which hold the room's password.
    import colorama
    import Utils
    Utils.init_logging("ZillionClient")
    from CommonClient import get_base_parser, server_loop
    from worlds.zillion.client import ZillionContext, zillion_sync_task

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = ZillionContext(args.connect, args.password)
        # The client waits for /sms only on Windows; every OS waits here, and pallago sends it once RetroArch answers.
        ctx.look_for_retroarch.clear()
        threading.Thread(target=send_sms, args=(ctx, asyncio.get_running_loop(), RETROARCH_COMMANDS),
                         daemon=True).start()
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="ServerLoop")
        ctx.run_cli()
        sync_task = asyncio.create_task(zillion_sync_task(ctx))
        await ctx.exit_event.wait()
        ctx.server_address = None
        await sync_task
        await ctx.shutdown()

    colorama.just_fix_windows_console()
    asyncio.run(main())
