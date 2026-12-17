"""Pretend to be Archipelago's BizHawk connector script, backed by RetroArch.

Archipelago's shared BizHawk client (worlds/_bizhawk) talks newline-delimited JSON over TCP
to a Lua script running inside BizHawk (data/lua/connector_bizhawk_generic.lua, SCRIPT_VERSION 1).
This bridge listens on the same ports and serves the same requests by translating them into
RetroArch network commands (UDP, network_cmd_enable = true), so the unmodified Python game
clients can run against RetroArch on macOS.

Timing, measured on RetroArch 1.22.2 + mGBA: RetroArch answers network commands once per video
frame, and every command that has arrived by then is answered against the same frame. So each
batch's reads go out together and see one consistent snapshot, like the Lua script, which runs a
whole batch between two frames. A batch that guards a write additionally pauses the game: a
GET_STATUS sent right after PAUSE_TOGGLE can still say PLAYING and a frame still runs, but from the
first reply that says PAUSED, memory stops changing (verified with a ROM that counts nonstop).

Usage: python3 ra_bizhawk_bridge.py [--retroarch-port 55355] [--rom patched.gb]
The ROM domain comes from the --rom file when given, since RetroArch only maps the ROM banks the game
has switched in (Game Boy); without it the ROM domain is read from RetroArch (GBA).
"""

import argparse
import asyncio
import base64
import json
import socket

SCRIPT_VERSION = 1
BIZHAWK_PORTS = range(43055, 43060)

# RetroArch GET_STATUS system id -> BizHawk emu.getsystemid()
SYSTEMS = {"game_boy_advance": "GBA", "game_boy": "GB", "nes": "NES", "nintendo_64": "N64"}
# The N64 core keeps RDRAM words in host (little-endian) order; BizHawk's domain is big-endian bytes.
SWAP32 = {"N64"}

# (system, BizHawk domain) -> base address in the core's memory map (what READ_CORE_MEMORY addresses)
# shortcut: only the GBA, GB, NES and N64 main memory domains; add the rest when a client needs them.
DOMAINS = {
    ("GBA", "System Bus"): 0x0000_0000,
    ("GBA", "EWRAM"): 0x0200_0000,
    ("GBA", "IWRAM"): 0x0300_0000,
    ("GBA", "ROM"): 0x0800_0000,
    ("GBA", "SRAM"): 0x0E00_0000,
    # shortcut: DMG WRAM only (one bank), all Pokemon Red and Blue uses; add banking for CGB games.
    ("GB", "System Bus"): 0x0000,
    ("GB", "WRAM"): 0xC000,
    ("GB", "HRAM"): 0xFF80,
    ("NES", "RAM"): 0x0000,
    ("NES", "WRAM"): 0x6000,  # battery RAM: Final Fantasy's client reads and writes its save here
    ("N64", "RDRAM"): 0x0000,
}

CHUNK = 1024  # bytes per READ/WRITE_CORE_MEMORY; RetroArch 1.22 + mGBA answers 2048, times out at 4096
NO_REPLY = ("PAUSE_TOGGLE", "SHOW_MSG")


class RetroArchError(Exception):
    """RetroArch is unreachable, has no content loaded, or answered out of step."""


class RetroArch:
    def __init__(self, host: str, port: int):
        self.addr = (host, port)
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.sock.setblocking(False)
        # Loopback only, like RetroArch: no other host can reach it. Bound explicitly because Windows can't recv
        # on an unbound socket.
        self.sock.bind(("127.0.0.1", 0))

    async def send(self, cmds: list[str], timeout: float = 1.0) -> list[str]:
        """Sends commands back to back, so RetroArch handles them in one frame; returns the replies in order."""
        loop = asyncio.get_running_loop()
        while True:  # drop stale replies left over from an earlier timeout
            try:
                self.sock.recv(65536)
            except BlockingIOError:
                break
            except ConnectionError:
                continue  # Windows reports an earlier ICMP port-unreachable here
        for cmd in cmds:
            self.sock.sendto(cmd.encode() + b"\n", self.addr)
        replies = []
        for cmd in cmds:
            if cmd.startswith(NO_REPLY):
                continue
            try:
                data = await self.reply(timeout)
            except (asyncio.TimeoutError, ConnectionError) as exc:  # Windows raises ConnectionResetError here
                raise RetroArchError(f"no reply to {cmd.split()[0]}") from exc
            reply = data.decode().strip()
            if reply.split(" ", 1)[0] != cmd.split(" ", 1)[0]:
                raise RetroArchError(f"reply out of step: sent {cmd[:40]!r}, got {reply[:40]!r}")
            replies.append(reply)
        return replies

    async def reply(self, timeout: float) -> bytes:
        """The next datagram from RetroArch's own address; any other local sender is ignored."""
        loop = asyncio.get_running_loop()
        deadline = loop.time() + timeout
        while True:
            data, source = await asyncio.wait_for(loop.sock_recvfrom(self.sock, 65536), max(0.0, deadline - loop.time()))
            if source[:2] == self.addr:
                return data

    async def status(self) -> tuple[str, str, str]:
        return parse_status((await self.send(["GET_STATUS"]))[0])


def parse_status(reply: str) -> tuple[str, str, str]:
    """GET_STATUS PLAYING system,content name,crc32=xxxx -> (state, system, CRC)."""
    parts = reply.split(" ", 2)
    if len(parts) < 3 or parts[1] not in ("PLAYING", "PAUSED"):
        raise RetroArchError(f"no content loaded: {reply}")
    system, _, rest = parts[2].partition(",")
    return parts[1], system, rest.rpartition("crc32=")[2].upper()


def chunks(addr: int, size: int) -> list[tuple[int, int]]:
    return [(addr + off, min(CHUNK, size - off)) for off in range(0, size, CHUNK)]


def read_span(op: dict) -> tuple[int, int]:
    """The core (start, length) to read for a RAM op: whole 4-byte words on swapped systems."""
    if not op["swap"]:
        return op["addr"], op["size"]
    start = op["addr"] & ~3
    return start, ((op["addr"] + op["size"] + 3) & ~3) - start


def nes_prg(rom: bytes) -> bytes:
    """The PRG ROM of an iNES file: after the 16-byte header and any 512-byte trainer (flags 6 bit 2)."""
    # shortcut: iNES 1.0 sizes only; NES 2.0's extended size byte is ignored, fine for 256 KiB Mega Man ROMs.
    start = 16 + (512 if rom[6] & 4 else 0)
    return rom[start:start + rom[4] * 0x4000]


def swap_words(data: bytes) -> bytes:
    """Reverses each 4-byte word: core (little-endian) order to BizHawk's big-endian bytes, and back."""
    return b"".join(data[i:i + 4][::-1] for i in range(0, len(data), 4))


def swapped_writes(addr: int, data: bytes) -> list[tuple[int, bytes]]:
    """Core-address runs that write big-endian data[] at BizHawk addr, one word at a time."""
    runs: list[tuple[int, bytes]] = []
    end = addr + len(data)
    for w in range(addr & ~3, end, 4):
        lo, hi = max(addr, w), min(end, w + 4)
        run = ((hi - 1) ^ 3, data[lo - addr:hi - addr][::-1])  # BizHawk byte a lives at core a ^ 3
        if runs and runs[-1][0] + len(runs[-1][1]) == run[0]:
            runs[-1] = (runs[-1][0], runs[-1][1] + run[1])
        else:
            runs.append(run)
    return runs


def parse_read(reply: str, addr: int, n: int) -> bytes:
    f = reply.split(" ")
    if int(f[1], 16) == addr and " ".join(f[2:5]) == "-1 no descriptor":
        # Unmapped, e.g. past the end of a small ROM: zeros, so every GBA handler's validate_rom
        # can probe its own offsets without an error aborting the handler search.
        # shortcut: a chunk straddling the end of the ROM reads as all zeros; fine for name probes.
        return bytes(n)
    if int(f[1], 16) != addr or f[2] == "-1":
        raise ValueError(f"read {addr:#x}+{n} failed: {reply}")
    data = bytes.fromhex("".join(f[2:]))
    if len(data) != n:
        raise ValueError(f"short read at {addr:#x}: wanted {n}, got {len(data)}")
    return data


class Bridge:
    def __init__(self, ra: RetroArch, rom: bytes | None = None):
        self.ra = ra
        self.rom = rom  # the patched ROM file; when set, the ROM domain is served from it, not RetroArch
        self.system, self.crc = "", ""

    def file_domain(self, domain: str) -> bytes | None:
        """The bytes of a domain served from the patched file, or None when RetroArch serves it."""
        if self.rom is None:
            return None
        if domain == "ROM":
            return self.rom
        if domain == "PRG ROM" and SYSTEMS.get(self.system) == "NES":
            return nes_prg(self.rom)
        return None

    def plan(self, req: dict) -> dict:
        """Decodes one request into an op; a bad request becomes an ERROR response, not a dropped batch."""
        op = {"req": req, "type": req["type"]}
        try:
            if op["type"] == "MEMORY_SIZE":
                # shortcut: only file-served domains; add RAM sizes when a client asks for one.
                data = self.file_domain(req["domain"])
                if data is None:
                    op["err"] = f"MEMORY_SIZE of {req['domain']!r} is not supported by the RetroArch bridge"
                else:
                    op["size"] = len(data)
                return op
            filedata = self.file_domain(req.get("domain")) if op["type"] in ("READ", "GUARD", "WRITE") else None
            op["file"] = filedata is not None
            if op["type"] in ("READ", "GUARD", "WRITE") and not op["file"]:
                key = (SYSTEMS.get(self.system), req["domain"])
                if key not in DOMAINS:
                    raise ValueError(f"unsupported memory domain {req['domain']!r} on {self.system}")
                op["addr"] = DOMAINS[key] + req["address"]
                op["swap"] = SYSTEMS.get(self.system) in SWAP32
            if op["type"] == "READ":
                op["size"] = req["size"]
            elif op["type"] == "GUARD":
                op["expected"] = base64.b64decode(req["expected_data"])
                op["size"] = len(op["expected"])
            elif op["type"] == "WRITE":
                op["data"] = base64.b64decode(req["value"])
            if op["file"] and op["type"] in ("READ", "GUARD"):
                # Past the end of the file reads as zeros, like unmapped RetroArch memory.
                op["data"] = filedata[req["address"]:req["address"] + op["size"]].ljust(op["size"], b"\0")
        except Exception as exc:
            op["err"] = str(exc)
        return op

    async def snapshot(self, ops: list[dict]) -> str:
        """One frame: GET_STATUS plus every RAM READ/GUARD read. Fills op["data"]; returns the run state."""
        reads = [op for op in ops if op["type"] in ("READ", "GUARD") and "err" not in op and not op["file"]]
        spans = {id(op): read_span(op) for op in reads}
        cmds = ["GET_STATUS"] + [f"READ_CORE_MEMORY {a:x} {n}" for op in reads for a, n in chunks(*spans[id(op)])]
        cmds += [f"SHOW_MSG {op['req']['message']}" for op in ops if op["type"] == "DISPLAY_MESSAGE"]
        replies = await self.ra.send(cmds)
        state, system, self.crc = parse_status(replies[0])
        if system != self.system:
            self.system = system
            raise ValueError("system changed")  # caller re-plans with the new memory map
        i = 1
        for op in reads:
            start, length = spans[id(op)]
            parts = chunks(start, length)
            try:
                raw = b"".join(parse_read(replies[i + k], a, n) for k, (a, n) in enumerate(parts))
                if op["swap"]:
                    raw = swap_words(raw)
                op["data"] = raw[op["addr"] - start:op["addr"] - start + op["size"]]
            except ValueError as exc:
                op["err"] = str(exc)
            i += len(parts)
        return state

    def respond(self, op: dict) -> dict:
        if "err" in op:
            return {"type": "ERROR", "err": op["err"]}
        t = op["type"]
        if t == "MEMORY_SIZE":
            return {"type": "MEMORY_SIZE_RESPONSE", "value": op["size"]}
        if t == "READ":
            return {"type": "READ_RESPONSE", "value": base64.b64encode(op["data"]).decode()}
        if t == "GUARD":
            return {"type": "GUARD_RESPONSE", "value": op["data"] == op["expected"], "address": op["req"]["address"]}
        if t == "WRITE":
            return {"type": "WRITE_RESPONSE"}
        if t == "PING":
            return {"type": "PONG"}
        if t == "SYSTEM":
            return {"type": "SYSTEM_RESPONSE", "value": SYSTEMS.get(self.system, self.system)}
        if t == "HASH":
            return {"type": "HASH_RESPONSE", "value": self.crc}
        if t in ("LOCK", "UNLOCK"):  # every batch is already atomic, so the frame lock is a no-op
            return {"type": t + "ED"}
        if t == "DISPLAY_MESSAGE":
            return {"type": "DISPLAY_MESSAGE_RESPONSE"}
        if t == "SET_MESSAGE_INTERVAL":
            return {"type": "SET_MESSAGE_INTERVAL_RESPONSE"}
        return {"type": "ERROR", "err": f"Unknown command: {t}"}

    async def batch(self, reqs: list[dict], paused_by_us: bool = False) -> list[dict] | None:
        """Returns the responses, or None when paused_by_us and RetroArch has not paused yet."""
        if not self.system:
            _, self.system, self.crc = await self.ra.status()
        ops = [self.plan(r) for r in reqs]
        try:
            state = await self.snapshot(ops)
        except ValueError:  # system changed under us: addresses were planned for the wrong console
            return await self.batch(reqs, paused_by_us)
        if paused_by_us and state != "PAUSED":
            return None

        # Same semantics as the Lua script: after a failed GUARD, repeat its response for the rest.
        res, failed, writes, guarded = [], None, [], False
        for op in ops:
            if failed is not None:
                res.append(failed)
                continue
            if op["type"] == "READ" and writes and not op["file"]:
                op["err"] = "READ after WRITE in one batch is not supported by the RetroArch bridge"
            if op["type"] == "WRITE" and op["file"]:
                op["err"] = "ROM is read-only"
            r = self.respond(op)
            if op["type"] == "GUARD" and "err" not in op:
                guarded = True
                if not r["value"]:
                    failed = r
            if op["type"] == "WRITE" and "err" not in op:
                writes.append((op, len(res)))
            res.append(r)
        if not writes:
            return res

        if guarded and state == "PLAYING" and not paused_by_us:
            await self.ra.send(["PAUSE_TOGGLE"])
            try:
                for _ in range(10):  # takes 2 frames in practice; re-checks the guards on a frozen frame
                    if (res := await self.batch(reqs, paused_by_us=True)) is not None:
                        return res
                # e.g. the player paused at the same moment, so our toggle un-paused; finally restores it
                raise RetroArchError("RetroArch did not pause for a guarded write")
            finally:
                await self.ra.send(["PAUSE_TOGGLE"])
                # Unpausing lags too; wait so the next batch doesn't read a stale PAUSED and skip pausing.
                for _ in range(10):
                    if (await self.ra.status())[0] == "PLAYING":
                        break

        cmds, owners = [], []
        for op, idx in writes:
            runs = swapped_writes(op["addr"], op["data"]) if op["swap"] else [(op["addr"], op["data"])]
            for start, data in runs:
                for a, n in chunks(start, len(data)):
                    off = a - start
                    cmds.append(f"WRITE_CORE_MEMORY {a:x} " + " ".join(f"{b:02x}" for b in data[off:off + n]))
                    owners.append(idx)
        for reply, idx in zip(await self.ra.send(cmds), owners):
            if reply.split(" ")[2] == "-1":  # e.g. "WRITE_CORE_MEMORY 8000000 -1 descriptor data is readonly"
                res[idx] = {"type": "ERROR", "err": reply}
        return res

    async def serve_client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            await self.ra.status()  # refuse until RetroArch has a game, so the client keeps retrying
            while line := await reader.readline():
                msg = line.decode().strip()
                out = str(SCRIPT_VERSION) if msg == "VERSION" else json.dumps(await self.batch(json.loads(msg)))
                writer.write(out.encode() + b"\n")
                await writer.drain()
        except RetroArchError as exc:
            # Closing makes the Archipelago client report "lost connection" and reconnect later.
            print(f"bridge: dropping client: {exc}")
        finally:
            writer.close()


async def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--retroarch-host", default="127.0.0.1")
    ap.add_argument("--retroarch-port", type=int, default=55355)
    ap.add_argument("--rom", help="the patched ROM file the core loaded; ROM reads come from it")
    args = ap.parse_args()
    rom = None
    if args.rom:
        with open(args.rom, "rb") as f:
            rom = f.read()
    bridge = Bridge(RetroArch(args.retroarch_host, args.retroarch_port), rom)
    for port in BIZHAWK_PORTS:
        try:
            server = await asyncio.start_server(bridge.serve_client, "127.0.0.1", port)
            break
        except OSError:
            continue
    else:
        raise SystemExit("all BizHawk connector ports 43055-43059 are in use")
    print(f"bridge: listening on 127.0.0.1:{port}, RetroArch at {args.retroarch_host}:{args.retroarch_port}")
    async with server:
        await server.serve_forever()


if __name__ == "__main__":
    asyncio.run(main())
