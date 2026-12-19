"""Gauntlet Legends: its own client, and the line that says the game is running in RetroArch."""

import logging
import urllib.parse


READY_LINE = "pallago: the game is running in RetroArch"  # games/gauntlet-legends.json's ready_line


def mark_gauntlet_running(socket_class) -> None:
    # The client's own "Connected to Retroarch" also follows a CONTENTLESS reply, so mark the game being loaded instead.
    status = socket_class.status
    marked = False

    async def tapped(self):
        nonlocal marked
        reply = await status(self)
        if not marked and reply and ("GET_STATUS PLAYING" in reply or "GET_STATUS PAUSED" in reply):
            marked = True
            logging.getLogger("Client").info(READY_LINE)
        return reply

    socket_class.status = tapped


def address(player: str, address: str) -> str:
    """The room address with the slot name in front of the host, where CommonClient reads it from a connect URL."""
    name = urllib.parse.quote(player, safe="")
    scheme, sep, rest = address.partition("://")
    return f"{scheme}://{name}@{rest}" if sep else f"{name}@{address}"


def start(argv: list[str], rom: str) -> None:
    from worlds.gl.GauntletLegendsClient import RetroSocket, launch
    mark_gauntlet_running(RetroSocket)
    launch(*argv)
