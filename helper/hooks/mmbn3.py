"""MegaMan Battle Network 3: its own client, beside pallago's link to the game."""

import asyncio
import json
import os
import sys
import threading

from hooks import SHIM_DIR


def serve_shim(shim, rom: str) -> None:
    try:
        asyncio.run(shim.serve(rom))
    except Exception as e:
        print(json.dumps({"error": f"pallago couldn't start the link to MegaMan Battle Network 3: {e}"}), flush=True)
        os._exit(1)


def start(argv: list[str], rom: str) -> None:
    # Mirrors MMBN3Client.py's __main__, minus its base-ROM check and patching, which pallago already did.
    sys.path.insert(0, SHIM_DIR)
    import ra_mmbn3_shim
    threading.Thread(target=serve_shim, args=(ra_mmbn3_shim, rom), daemon=True).start()
    import Utils
    Utils.init_logging("MMBN3Client")
    from CommonClient import get_base_parser, server_loop
    from MMBN3Client import MMBN3Context, gba_sync_task

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = MMBN3Context(args.connect, args.password)
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="Server Loop")
        ctx.run_cli()
        ctx.gba_sync_task = asyncio.create_task(gba_sync_task(ctx), name="GBA Sync")
        await ctx.exit_event.wait()
        ctx.server_address = None
        await ctx.shutdown()
        if ctx.gba_sync_task:
            await ctx.gba_sync_task

    asyncio.run(main())
