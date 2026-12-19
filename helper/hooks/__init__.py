"""Code shared by hooks and play.py. hooks/<name>.py is loaded by play.py by the name a games/ file gives in "client" or "patch.handler" (games/README.md)."""

import asyncio
import os
import socket
import time


class PlayError(Exception):
    """A failure the player can act on; its message is shown as is."""


SHIM_DIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "bridge")


RETROARCH_COMMANDS = ("127.0.0.1", 55355)  # pallago's RetroArch command port, NETWORK_CONFIG in play_supervisor.rs


def wait_for_retroarch(address: tuple[str, int]) -> None:
    """Returns once RetroArch answers on its command port. A plain socket on purpose: the Windows bug the Zillion
    client waits out (python/cpython#91227) breaks asyncio's UDP transport, not this."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
        s.settimeout(1)
        while True:
            try:
                s.sendto(b"VERSION", address)
                s.recvfrom(64)
                return
            except OSError:  # nothing listening yet (Windows reports that as a reset) or no answer in time
                time.sleep(0.5)


def run_client(argv: list[str], log_name: str, module: str, context: str, sync: str) -> None:
    # Mirrors the __main__ block of Archipelago's client module, minus its GUI and its patch and launch steps.
    import importlib
    import Utils
    Utils.init_logging(log_name)
    from CommonClient import get_base_parser, server_loop
    client = importlib.import_module(module)

    async def main() -> None:
        args = get_base_parser().parse_args(argv)
        ctx = getattr(client, context)(args.connect, args.password)
        ctx.server_task = asyncio.create_task(server_loop(ctx), name="Server Loop")
        ctx.run_cli()
        sync_task = f"{sync}_sync_task"  # the client's own attribute name, as its __main__ block sets it
        setattr(ctx, sync_task, asyncio.create_task(getattr(client, sync_task)(ctx), name="Sync"))
        await ctx.exit_event.wait()
        ctx.server_address = None
        await ctx.shutdown()
        if task := getattr(ctx, sync_task):
            await task

    asyncio.run(main())
