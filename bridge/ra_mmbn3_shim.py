"""Pretend to be Archipelago's BizHawk script connector_mmbn3.lua (script version 4), backed by RetroArch.

MegaMan Battle Network 3's Archipelago client (MMBN3Client.py) talks JSON lines on localhost:28922 to a
Lua script inside BizHawk. That script holds the game logic: it reads the location flags and the slot
name from the ROM, decides when the game can take an item, and gives items by read-modify-write of RAM.
This shim listens on the same port, speaks the same protocol, and runs the same logic through RetroArch's
network commands (the mGBA core), reusing the UDP client from ra_bizhawk_bridge.py.

ROM reads come from the --rom file, not RetroArch: bus address 0x08000000 + n is file offset n. A give
pauses the game first, because it reads and then writes RAM and the game must not change it in between.

Usage: python3 ra_mmbn3_shim.py --rom patched.gba [--retroarch-port 55355] [--port 28922]
"""

import argparse
import asyncio
import contextlib
import json
import socket

from ra_bizhawk_bridge import RetroArch, RetroArchError, parse_read, parse_status

SCRIPT_VERSION = 4
EWRAM = 0x0200_0000
ROM_BASE = 0x0800_0000
NAME_OFFSET = 0x7F_FFC0  # file offset, read from the ROM domain by the Lua
CHIP_CODES = 0x0801_1510  # bus address of the chip code table, 0x20 bytes per chip
KEY_ITEMS = 0x0200_19C0
CHIPS = 0x0200_1F60
PROGRAMS = 0x0200_1A80
SUBCHIPS = 0x0200_1A30
ITEM_INDEX = 0x0200_00AE
SHORTCUT_FLAGS = 0x0200_0032
ZENNY = 0x0200_18F4  # u32
FRAGS = 0x0200_18F8  # u16
MAX_HP = 0x0200_18A2  # u16
REG_MEMORY = 0x0200_1897
UNDERNET_FLAGS = [0x0200_19DB, 0x0200_19DC, 0x0200_19DD, 0x0200_19DE, 0x0200_19DF, 0x0200_19E0, 0x0200_19FA, 0x0200_19E2]
UNDERNET_ITEMS = [27, 28, 29, 30, 31, 32, 58, 34]  # key item id for undernet rank 1..8
MENU, TRANSITION, DIALOG, SCREEN = 0x0200_027A, 0x0200_1880, 0x0200_9480, 0x0200_97F8
ITEMABLE_READS = [(MENU, 1), (TRANSITION, 1), (DIALOG, 1), (SCREEN, 1)]
CANARY = 0x1A9  # offsets into the 0x434 bytes of location flags
GAME_COMPLETE_FLAG = 0x433

NONITEM, IDLE = "non-itemable", "idle"  # the Lua's two item states the give path needs


def itemable(menu: int, transition: int, dialog: int, screen: int) -> bool:
    return not (menu & 0x10 or transition & 0x10 or dialog & 0x01 or screen == 0x08 or (screen & 0x04) == 0)


def program_color_index(program_id: int, color: int) -> int:
    if program_id == 24:  # OilBody does not follow the rules
        return 3
    if 20 <= program_id <= 47:
        return color - 1
    if program_id > 47:
        return 0
    if program_id == 3:  # BrakChrg only comes in orange
        return 0
    return 3


class Shim:
    def __init__(self, ra: RetroArch, rom: bytes):
        self.ra, self.rom = ra, rom
        self.lock = asyncio.Lock()  # the reply and the item task share one UDP socket and must not interleave
        self.items: list[dict] = []
        self.debug = False
        self.item_state = NONITEM
        self.game_complete = False  # sticky, as in the Lua

    async def frame(self, reads: list[tuple[int, int]]) -> tuple[str, list[bytes]]:
        """GET_STATUS and the reads in one batch, so they see one frame. Raises unless it is the GBA with content."""
        replies = await self.ra.send(["GET_STATUS"] + [f"READ_CORE_MEMORY {a:x} {n}" for a, n in reads])
        state, system, _ = parse_status(replies[0])
        if system != "game_boy_advance":
            raise RetroArchError(f"core is {system}, not game_boy_advance")
        try:
            return state, [parse_read(r, a, n) for r, (a, n) in zip(replies[1:], reads)]
        except ValueError as exc:
            raise RetroArchError(str(exc)) from exc

    async def get(self, addr: int, size: int = 1, signed: bool = False) -> int:
        return int.from_bytes((await self.frame([(addr, size)]))[1][0], "little", signed=signed)

    async def put(self, addr: int, value: int, size: int = 1) -> None:
        data = (value % (1 << 8 * size)).to_bytes(size, "little")  # masked to the field's width
        reply = (await self.ra.send([f"WRITE_CORE_MEMORY {addr:x} " + " ".join(f"{b:02x}" for b in data)]))[0]
        if reply.split(" ")[2] == "-1":
            raise RetroArchError(reply)

    async def add(self, addr: int, delta: int, size: int = 1) -> None:
        await self.put(addr, await self.get(addr, size) + delta, size)

    async def say(self, text: str) -> None:
        await self.ra.send([f"SHOW_MSG {text}"])  # no reply

    def rom_byte(self, bus_addr: int) -> int:
        off = bus_addr - ROM_BASE
        return self.rom[off] if 0 <= off < len(self.rom) else 0

    async def reply(self) -> dict:
        _, (block, screen, transition) = await self.frame([(EWRAM, 0x434), (SCREEN, 1), (TRANSITION, 1)])
        trusted = block[CANARY] != 0xFF  # 0xFF means the save RAM cannot be trusted
        if trusted and screen[0] & 0x04 and block[GAME_COMPLETE_FLAG] & 0x01:
            self.game_complete = True
        locations = {} if not trusted or transition[0] & 0x10 else {f"{EWRAM + i:x}": v for i, v in enumerate(block)}
        name = self.rom[NAME_OFFSET:NAME_OFFSET + 63].ljust(63, b"\0")
        return {"playerName": list(name), "scriptVersion": SCRIPT_VERSION,
                "locations": locations, "gameComplete": self.game_complete}

    async def open_shortcuts(self) -> None:
        _, data = await self.frame([(KEY_ITEMS + i, 1) for i in (92, 93, 94, 95)] + [(SHORTCUT_FLAGS, 1)])
        want = 0
        for have, bit in zip(data[:4], (0x10, 0x08, 0x20, 0x40)):
            if have[0]:
                want |= bit
        if want & ~data[4][0]:
            async with self.paused():  # the flags byte is read-modify-written, so the game must not change it meanwhile
                flags = (await self.frame([(SHORTCUT_FLAGS, 1)]))[1][0][0]
                await self.put(SHORTCUT_FLAGS, flags | want)

    async def can_take_item(self) -> bool:
        _, data = await self.frame(ITEMABLE_READS)
        return itemable(*(d[0] for d in data))

    async def load_index(self) -> int:
        index = await self.get(ITEM_INDEX, 2, signed=True)
        if index < 0:
            await self.put(ITEM_INDEX, 0, 2)
            return 0
        return index

    @contextlib.asynccontextmanager
    async def paused(self):
        """Pauses RetroArch if it is running, and resumes it after the body. Leaves an already paused game alone."""
        toggled = (await self.ra.status())[0] == "PLAYING"
        if toggled:
            await self.ra.send(["PAUSE_TOGGLE"])
        try:
            if toggled:
                # The toggle lands a frame or two late: the first GET_STATUS after it can still say PLAYING.
                for _ in range(10):
                    if (await self.ra.status())[0] == "PAUSED":
                        break
                else:
                    raise RetroArchError("RetroArch did not pause for an item")
            yield
        finally:
            if toggled:
                await self.ra.send(["PAUSE_TOGGLE"])
                for _ in range(10):  # unpausing lags too; the next read must not see a stale PAUSED
                    if (await self.ra.status())[0] == "PLAYING":
                        break

    async def give(self) -> None:
        """Gives the next item, rechecking with the game paused that it can still take one."""
        async with self.paused():
            if not await self.can_take_item():
                return
            index = await self.load_index()
            if len(self.items) <= index:
                return
            item = self.items[index]
            await self.apply(item)
            # saved after the item, as the Lua does: if RetroArch fails midway, the item is re-given next pass rather than lost
            await self.put(ITEM_INDEX, item["itemIndex"], 2)

    async def item_pass(self) -> None:
        ok = await self.can_take_item()
        if self.item_state == NONITEM:
            if ok:
                self.item_state = IDLE
            return
        if not ok:
            self.item_state = NONITEM
            return
        if len(self.items) > await self.load_index():
            await self.give()
            self.item_state = NONITEM

    async def undernet_rank(self) -> int:
        _, data = await self.frame([(a, 1) for a in UNDERNET_FLAGS])
        for rank, flag in enumerate(data, 1):
            if flag[0] == 0:
                return rank
        return 9

    async def change_zenny(self, val: int) -> None:
        cur = await self.get(ZENNY, 4)
        await self.put(ZENNY, 0 if cur <= abs(val) and val < 0 else min(cur + val, 999999), 4)

    async def change_frags(self, val: int) -> None:
        cur = await self.get(FRAGS, 2)
        await self.put(FRAGS, 0 if cur <= abs(val) and val < 0 else min(cur + val, 9999), 2)

    async def change_max_health(self, val: int) -> None:
        await self.put(MAX_HP, min(await self.get(MAX_HP, 2) + val, 9999), 2)

    async def apply(self, item: dict) -> None:
        kind, sender, count = item["type"], item["sender"], item.get("count")
        msg = None
        if kind == "undernet":
            rank = await self.undernet_rank()
            if rank > 8:
                await self.change_frags(20)
                msg = f"Receiving extra Undernet Rank from {sender}, +20 BugFrags"
            else:
                await self.add(KEY_ITEMS + UNDERNET_ITEMS[rank - 1], count)
                msg = f"Received Undernet Rank from player {sender}"
        elif kind == "chip":
            code_index = next((i for i in range(6) if self.rom_byte(CHIP_CODES + 0x20 * item["itemID"] + i) == item["subItemID"]), 0)
            await self.add(CHIPS + 0x12 * item["itemID"] + code_index, count)
            msg = f"Received Chip {item['itemName']} from player {sender}"
        elif kind == "key":
            await self.add(KEY_ITEMS + item["itemID"], count)
            if item["itemID"] == 96:  # HPMemory raises the counter, not the HP
                await self.change_max_health(20)
            if item["itemID"] in (98, 99, 100):  # RegUps: one, two or three steps
                await self.add(REG_MEMORY, item["itemID"] - 97)
            msg = f"Received Key Item {item['itemName']} from player {sender}"
        elif kind == "subchip":
            await self.add(SUBCHIPS + item["itemID"] - 112, count)
            msg = f"Received SubChip {item['itemName']} from player {sender}"
        elif kind == "zenny":
            await self.change_zenny(count)
            msg = f"Received {count}z from {sender}"
        elif kind == "program":
            await self.add(PROGRAMS + 4 * item["itemID"] + program_color_index(item["itemID"], item["subItemID"]), count)
            msg = f"Received Program {item['itemName']} from player {sender}"
        elif kind == "bugfrag":
            await self.change_frags(count)
            msg = f"Received {count} BugFrag(s) from {sender}"
        if msg:
            await self.say(msg)

    async def item_loop(self) -> None:
        while True:
            await asyncio.sleep(0.1)  # the Lua does this once a frame
            try:
                async with self.lock:
                    await self.item_pass()
            except RetroArchError:
                pass  # RetroArch gone or no game: try again next pass
            except Exception as exc:  # e.g. a malformed item: keep delivering the rest
                print(f"shim: item pass failed: {exc}")

    async def serve_client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            while line := await reader.readline():
                msg = json.loads(line)
                self.items, self.debug = msg.get("items", []), msg.get("debug", False)
                async with self.lock:
                    try:
                        out = await self.reply()
                    except RetroArchError:
                        continue  # no reply: the client times out and reconnects
                    writer.write(json.dumps(out).encode() + b"\n")
                    await writer.drain()
                    with contextlib.suppress(RetroArchError):
                        await self.open_shortcuts()
        except Exception as exc:  # a broken client must not take the server down
            print(f"shim: dropping client: {exc}")
        finally:
            writer.close()


async def serve(rom_path: str, retroarch_port: int = 55355, port: int = 28922) -> None:
    with open(rom_path, "rb") as f:
        rom = f.read()
    ra = RetroArch("127.0.0.1", retroarch_port)
    ra.sock.close()  # the shared class binds every interface; a loopback-bound socket can't receive datagrams from other hosts
    ra.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    ra.sock.setblocking(False)
    ra.sock.bind(("127.0.0.1", 0))
    shim = Shim(ra, rom)
    server = await asyncio.start_server(shim.serve_client, "127.0.0.1", port)  # raises OSError if the port is taken
    print(f"shim: listening on 127.0.0.1:{port}, RetroArch at 127.0.0.1:{retroarch_port}")
    items_task = asyncio.create_task(shim.item_loop())  # one task for the shim's lifetime, whichever client is connected
    try:
        async with server:
            await server.serve_forever()
    finally:
        items_task.cancel()


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rom", required=True, help="the patched ROM file the game runs from")
    ap.add_argument("--retroarch-port", type=int, default=55355)
    ap.add_argument("--port", type=int, default=28922)
    args = ap.parse_args()
    asyncio.run(serve(args.rom, args.retroarch_port, args.port))


if __name__ == "__main__":
    main()
