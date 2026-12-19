"""Runs Archipelago's own Lua connector scripts (Ocarina of Time, The Legend of Zelda) against RetroArch.

Those scripts were written for BizHawk, which has Lua functions for reading and writing emulated
memory, drawing on screen, and TCP sockets. This module runs the scripts unchanged in Lua 5.4 (lupa)
and supplies those functions: memory calls go to a Console, which for RetroArch asks for memory over
RetroArch's network commands; socket calls are plain TCP on 127.0.0.1.

Why a frame can be thrown away. BizHawk runs a script between two game frames, so every memory read
and write of one script frame sees the same game state. RetroArch answers network commands once per
video frame while the game keeps running, so RetroArchConsole fetches the memory a script frame needs
in one batch and, if the frame wrote something that changes memory, pauses the game around the check
and the writes. The writes were decided from bytes the frame read. If those bytes are unchanged on the
frozen game, running the frame there would have done exactly the same, so the writes are safe. If they
changed, the Lua state has moved on from a frame that never existed, so the host throws the script away
and reloads it. The scripts rebuild their state from game memory and from the client's next message.
"""

import asyncio
import logging
import os
import select
import socket
import sys
import threading
import time
from dataclasses import dataclass

from lupa import lua54

from ra_bizhawk_bridge import (RetroArch, RetroArchError, chunks, nes_prg, parse_read, parse_status,
                               swap_words, swapped_writes)

PAGE = 1024  # bytes per cached page; a page is one READ_CORE_MEMORY
# Pages remembered across frames and refetched together by a frame's first miss. One batch's replies
# (about 3 KB each) must fit the UDP receive buffer, which Linux caps near 200 KB.
# shortcut: a frame touching more pages than this never settles; raise it (and the buffer) if a game needs it.
LEARN_CAP = 64
RECV_BUFFER = 4 << 20
MAX_LINE = 1 << 20  # bytes a client may send without a newline before the host closes it
POLLS = 10  # status checks while waiting for a pause or a resume, as in ra_bizhawk_bridge
PRG = "PRG ROM"
BIT_LUA = """{
  check = function(v, b) return ((v >> b) & 1) == 1 end,
  set = function(v, b) return v | (1 << b) end,
  clear = function(v, b) return v & ~(1 << b) end,
  band = function(a, b) return a & b end,
  bor = function(a, b) return a | b end,
  bxor = function(a, b) return a ~ b end,
  bnot = function(v) return ~v end,
  lshift = function(a, b) return a << b end,
  rshift = function(a, b) return a >> b end,
}"""


class HostError(Exception):
    """A failure the player can act on; message shown as is."""


class Console:
    """Where a script's memory calls go. Addresses are BizHawk's, within the named domain."""

    def domains(self) -> list[str]:
        raise NotImplementedError

    def main_domain(self) -> str:
        raise NotImplementedError

    def read(self, domain: str, addr: int, n: int) -> bytes:
        raise NotImplementedError

    def write(self, domain: str, addr: int, data: bytes) -> None:
        raise NotImplementedError

    def end_tick(self) -> bool:
        """Called after every resumed frame; True means the frame's effects stand."""
        raise NotImplementedError

    def has_domain(self, name: str) -> bool:
        return name in self.domains()

    def abort_frame(self) -> None:
        """Drops what the current frame buffered, for a frame that ended without end_tick."""


class DirectConsole(Console):
    """BizHawk semantics with plain bytearrays: the reference the tests compare against."""

    def __init__(self, memories: dict[str, bytearray], main: str, order: list[str] | None = None):
        self.memories = memories
        self._main = main
        self._order = list(order or memories)

    def domains(self) -> list[str]:
        return list(self._order)

    def main_domain(self) -> str:
        return self._main

    def _mem(self, domain: str, addr: int, n: int) -> bytearray:
        if domain not in self.memories:
            raise ValueError(f"unsupported memory domain {domain!r}")
        mem = self.memories[domain]
        if addr < 0 or n < 0 or addr + n > len(mem):
            raise IndexError(f"{domain} {addr:#x}+{n} is outside its {len(mem):#x} bytes")
        return mem

    def read(self, domain: str, addr: int, n: int) -> bytes:
        return bytes(self._mem(domain, addr, n)[addr:addr + n])

    def write(self, domain: str, addr: int, data: bytes) -> None:
        self._mem(domain, addr, len(data))[addr:addr + len(data)] = data

    def end_tick(self) -> bool:
        return True


@dataclass
class _Space:
    base: int  # core address of the domain's byte 0 (RAM domains)
    size: int
    file: bytes | None = None  # read-only bytes served from the ROM file, not from RetroArch


def _keys(sp: _Space, addr: int, n: int) -> list[int]:
    """Core addresses of the pages covering domain bytes [addr, addr+n)."""
    if n <= 0:
        return []
    return [sp.base + a for a in range(addr & ~(PAGE - 1), addr + n, PAGE)]


def _gather(pages: dict, sp: _Space, addr: int, n: int) -> bytes:
    out = bytearray()
    for key in _keys(sp, addr, n):
        start = key - sp.base
        lo, hi = max(addr, start), min(addr + n, start + PAGE)
        out += pages[key][lo - start:hi - start]
    return bytes(out)


class RetroArchConsole(Console):
    """Memory through RetroArch's network commands, giving each script frame one consistent view.

    Reads come from a per-frame cache of 1 KiB pages. The first miss of a frame fetches, in one send,
    GET_STATUS plus every page learned in earlier frames plus the missed page, so the frame sees one
    game frame. Later misses fetch just their page. Writes are buffered and also patched into the cache
    so later reads in the frame see them. Each read is logged with the game's own bytes (before this
    frame's writes), which is what the pause check compares.

    end_tick: if no written byte ends up different from the value it had when fetched, the frame changed
    nothing, so it returns True with no pause and no writes. Otherwise the game is paused (if it was
    running) and every game byte the frame read before its last write is re-read on the frozen game.
    Equal bytes: the written bytes are sent with their final values, the game resumes, and True is
    returned. Different bytes: nothing is written, the game resumes, and False is returned.
    """

    def __init__(self, ra: RetroArch, system: str, rom: bytes | None = None):
        if system == "nintendo_64":
            self.spaces = {"RDRAM": _Space(0, 8 << 20)}
            self.order, self.main = ["RDRAM"], "RDRAM"
        elif system == "nes":
            prg = nes_prg(rom) if rom is not None else b""
            self.spaces = {"WRAM": _Space(0x6000, 0x2000), "RAM": _Space(0, 0x800),
                           "System Bus": _Space(0, 0x10000), "Battery RAM": _Space(0x6000, 0x2000),
                           PRG: _Space(0, len(prg), prg)}
            self.order, self.main = ["WRAM", "RAM", "System Bus", PRG], "RAM"
        else:
            raise ValueError(f"no memory map for {system!r}")
        self.ra, self.system = ra, system
        try:  # RetroArch answers a whole batch before we read any of it
            ra.sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, RECV_BUFFER)
        except OSError:
            pass  # the system keeps its own maximum
        self.swap = system == "nintendo_64"  # the N64 core keeps RDRAM words little-endian
        self.loop = asyncio.new_event_loop()
        self.learned: dict[int, None] = {}  # core page -> None, least recently touched first
        self.seq = 0
        self.unsure = False  # our last unpause never showed: a PAUSED status may be our own pause, not a frozen game
        self._reset()

    def _reset(self) -> None:
        self.pages: dict[int, bytearray] = {}  # core page -> bytes this frame sees (our writes applied)
        self.base: dict[int, bytes] = {}  # core page -> game bytes as fetched
        self.log: list[tuple[str, int, bytes, int]] = []  # (domain, addr, game bytes, seq) per read
        self.writes: list[tuple[str, int, bytes, int]] = []  # (domain, addr, bytes, seq)
        self.fetches = 0  # sends this frame read memory with; more than one spans game frames
        self.frame_state: str | None = None

    def domains(self) -> list[str]:
        return list(self.order)

    def main_domain(self) -> str:
        return self.main

    def has_domain(self, name: str) -> bool:
        return name in self.spaces

    def _locate(self, domain: str, addr: int, n: int) -> _Space:
        if domain not in self.spaces:
            raise ValueError(f"unsupported memory domain {domain!r} on {self.system}")
        sp = self.spaces[domain]
        if addr < 0 or n < 0 or addr + n > sp.size:
            raise IndexError(f"{domain} {addr:#x}+{n} is outside its {sp.size:#x} bytes")
        return sp

    def read(self, domain: str, addr: int, n: int) -> bytes:
        sp = self._locate(domain, addr, n)
        if sp.file is not None:
            return sp.file[addr:addr + n]
        for key in _keys(sp, addr, n):
            self._page(key)
        seen = _gather(self.pages, sp, addr, n)
        if n:
            self.seq += 1
            self.log.append((domain, addr, _gather(self.base, sp, addr, n), self.seq))
        return seen

    def write(self, domain: str, addr: int, data: bytes) -> None:
        sp = self._locate(domain, addr, len(data))
        if sp.file is not None:
            raise ValueError(f"{domain} is read-only")
        if not data:
            return
        data = bytes(data)
        keys = _keys(sp, addr, len(data))
        for key in keys:
            self._page(key)
        self.seq += 1
        self.writes.append((domain, addr, data, self.seq))
        for key in keys:
            start = key - sp.base
            lo, hi = max(addr, start), min(addr + len(data), start + PAGE)
            self.pages[key][lo - start:hi - start] = data[lo - addr:hi - addr]

    def end_tick(self) -> bool:
        try:
            if self.fetches > 1:
                return False  # read across game frames; the retry finds every page learned and fetches once
            return self._commit() if self.writes else True
        finally:
            self._reset()

    def abort_frame(self) -> None:
        self._reset()

    def _page(self, key: int) -> None:
        if key not in self.pages:
            self.fetches += 1
            if self.fetches > 1:
                self._fetch([key], status=False)
            else:
                keys = list(self.learned)
                if key not in self.learned:
                    keys.append(key)
                self._fetch(keys, status=True)
        self.learned.pop(key, None)
        self.learned[key] = None
        if len(self.learned) > LEARN_CAP:
            del self.learned[next(iter(self.learned))]

    def _fetch(self, keys: list[int], status: bool) -> None:
        cmds = ["GET_STATUS"] if status else []
        cmds += [f"READ_CORE_MEMORY {k:x} {PAGE}" for k in keys]
        replies = self._send(cmds)
        if status:
            self.frame_state = self._status(replies[0])
            replies = replies[1:]
        for key, reply in zip(keys, replies):
            data = self._page_bytes(reply, key)
            self.base[key] = data
            self.pages[key] = bytearray(data)

    def _page_bytes(self, reply: str, key: int) -> bytes:
        try:
            raw = parse_read(reply, key, PAGE)
        except ValueError as exc:
            raise RetroArchError(str(exc)) from exc
        return swap_words(raw) if self.swap else raw

    def _status(self, reply: str) -> str:
        state, system, _ = parse_status(reply)
        if system != self.system:
            raise RetroArchError(f"RetroArch runs {system}, not {self.system}")
        return state

    def _commit(self) -> bool:
        # Written bytes by core address, with the value the frame leaves in them.
        written: dict[int, int] = {}
        for domain, addr, data, _ in self.writes:
            sp = self.spaces[domain]
            for c in range(sp.base + addr, sp.base + addr + len(data)):
                written[c] = self.pages[c & ~(PAGE - 1)][c & (PAGE - 1)]
        if all(self.base[c & ~(PAGE - 1)][c & (PAGE - 1)] == v for c, v in written.items()):
            return True  # the frame wrote only what was already there: no pause, nothing sent

        reads = self.log  # reads after the last write feed the reply, so they must match the paused game too
        state = self.frame_state
        if self.unsure:
            state = self._run(self.ra.status())[0]
            if state != "PLAYING":
                return False  # PAUSED may still be our pause showing late, so the game may not be frozen: write nothing
            self.unsure = False
        toggled = state == "PLAYING"
        if toggled:
            self._send(["PAUSE_TOGGLE"])
        try:
            fresh = self._frozen(reads)
        except Exception:
            if toggled:
                self._resume()
            raise
        if not all(_gather(fresh, self.spaces[d], a, len(g)) == g for d, a, g, _ in reads):
            if toggled:
                self._resume()
            return False

        cmds = self._write_cmds(written)
        if toggled:
            cmds.append("PAUSE_TOGGLE")  # same send: the writes land while paused, then the game runs
        for reply in self._send(cmds):
            if reply.split(" ")[2] == "-1":
                raise RetroArchError(reply)
        if toggled:
            self._wait_playing()
        return True

    def _frozen(self, reads) -> dict[int, bytes]:
        """Polls until RetroArch reports PAUSED, returning the pages the reads came from as the paused game has them."""
        keys = list(dict.fromkeys(k for d, a, g, _ in reads for k in _keys(self.spaces[d], a, len(g))))
        for _ in range(POLLS):
            replies = self._send(["GET_STATUS"] + [f"READ_CORE_MEMORY {k:x} {PAGE}" for k in keys])
            if self._status(replies[0]) == "PAUSED":
                return {k: self._page_bytes(r, k) for k, r in zip(keys, replies[1:])}
        raise RetroArchError("RetroArch did not pause for a guarded write")

    def _write_cmds(self, written: dict[int, int]) -> list[str]:
        runs: list[tuple[int, bytes]] = []  # consecutive core addresses with their final values
        for c in sorted(written):
            if runs and runs[-1][0] + len(runs[-1][1]) == c:
                runs[-1] = (runs[-1][0], runs[-1][1] + bytes([written[c]]))
            else:
                runs.append((c, bytes([written[c]])))
        cmds = []
        for start, data in runs:
            # N64: start is a BizHawk address (the RDRAM domain begins at 0), so swap it into core order.
            for p_start, p_data in (swapped_writes(start, data) if self.swap else [(start, data)]):
                for a, n in chunks(p_start, len(p_data)):
                    off = a - p_start
                    cmds.append(f"WRITE_CORE_MEMORY {a:x} " + " ".join(f"{b:02x}" for b in p_data[off:off + n]))
        return cmds

    def _resume(self) -> None:
        self._send(["PAUSE_TOGGLE"])
        self._wait_playing()

    def _wait_playing(self) -> None:
        # Unpausing lags a few commands: wait, so the next frame does not read PAUSED and skip its pause.
        for _ in range(POLLS):
            if self._run(self.ra.status())[0] == "PLAYING":
                return
        # Raising here would replay a frame whose writes landed; instead no frame writes until the game is seen running.
        logging.getLogger("lua").warning("RetroArch did not resume after a guarded write; writes wait until it runs")
        self.unsure = True

    def _send(self, cmds: list[str]) -> list[str]:
        return self._run(self.ra.send(cmds))

    def _run(self, coro):
        return self.loop.run_until_complete(coro)


def is_ready(ready: dict, console: Console) -> bool:
    """Whether the game is running, by a games/ file's lua_host ready check (games/README.md). Without a pointer,
    one byte at 0 of the domain must read (RetroArchError while RetroArch has no game). With one, the 4-byte
    big-endian value at its address must lie within [low, high), and each offset in then reads the next value at
    the last one minus low plus the offset, checked the same way."""
    domain, pointer = ready["domain"], ready.get("pointer")
    if pointer is None:
        console.read(domain, 0, 1)
        console.end_tick()
        return True
    low, high = pointer["within"]
    value = int.from_bytes(console.read(domain, pointer["at"], 4), "big")
    held = low <= value < high
    for offset in pointer["then"]:
        if not held:
            break
        value = int.from_bytes(console.read(domain, value - low + offset, 4), "big")
        held = low <= value < high
    console.end_tick()
    return held


class _Endpoint:
    """A listening socket or an accepted client, as the Lua script sees it."""

    def __init__(self, sock: socket.socket):
        self.sock = sock
        self.timeout = None  # None blocks, 0 does not wait
        self.buf = b""

    def ready(self) -> bool:
        return bool(select.select([self.sock], [], [], self.timeout)[0])


def _alive(ep: _Endpoint) -> bool:
    """False once the peer has closed the connection (a readable socket with nothing to peek at)."""
    try:
        if not select.select([ep.sock], [], [], 0)[0]:
            return True
        return ep.sock.recv(1, socket.MSG_PEEK) != b""
    except OSError:
        return False


def _public_only(obj, name, is_setting):
    """lupa's attribute filter: a script may not reach a Python object's underscore attributes (__class__ and on)."""
    if isinstance(name, str) and name.startswith("_"):
        raise AttributeError(f"{name} is not available to the script")
    return name


def _ignore(*args):
    return None


class LuaHost:
    """Runs one connector script in its own Lua runtime, one game frame per frame() call."""

    def __init__(self, script: str, lua_dir: str, console: Console, ports: dict[int, int] | None = None,
                 log=None):
        self.script, self.lua_dir, self.console = script, lua_dir, console
        self.ports = ports or {}
        self.log = log or logging.getLogger("lua").debug
        self.L = None
        self.co = None
        self.frames = 0
        self.cur_domain = console.main_domain()
        # Sockets outlive a reloaded script: only stop() closes them, so the client never sees the host drop it.
        self.listeners: dict[int, _Endpoint] = {}  # mapped port -> listening socket
        self.clients: list[_Endpoint] = []  # accepted connections still open, oldest first
        self.taken: list[tuple[_Endpoint, bytes]] = []  # lines the current frame read, pushed back if it is dropped
        self.pending: list[tuple[_Endpoint, bytes]] = []
        self.ended = ""  # why the last script run ended, for the reload line
        self.said = ""  # the script's last printed message
        self.accepted = 0  # client connections the listeners have accepted

    def start(self) -> None:
        L = lua54.LuaRuntime(unpack_returned_tuples=True, register_eval=False, register_builtins=False,
                             attribute_filter=_public_only)
        self.L, self.frames, self.cur_domain = L, 0, self.console.main_domain()
        self.taken, self.pending, self.said = [], [], ""
        G = L.globals()
        # The script gets plain Lua and the stand-ins below: no Python, files, processes, native code or debug hooks.
        for name in ("python", "os", "io", "debug"):
            G[name] = None
            G.package.loaded[name] = None
        G.load = G.loadfile = G.loadstring = G.package.loadlib = None
        G.package.cpath = ""
        G.package.path = self.lua_dir + "/?.lua"
        G.package.loaded.socket = L.table_from({"bind": self._bind})
        G.memory = self._memory_api(L, main_only=False)
        G.mainmemory = self._memory_api(L, main_only=True)
        G.bit = L.eval(BIT_LUA)
        G.client = L.table_from({"getversion": lambda: "2.9.1", "screenwidth": lambda: 256,
                                 "screenheight": lambda: 240})
        G.console = L.table_from({"log": self._print})
        G.print = self._print
        # shortcut: on-screen text from the Lua is dropped; the client also logs it. Upgrade: send SHOW_MSG for new messages.
        G.gui = L.table_from({name: _ignore for name in ("drawText", "drawEllipse", "addmessage", "text",
                                                         "clearGraphics", "drawString")})
        G.emu = L.table_from({"frameadvance": L.eval("coroutine.yield"),
                              "framecount": lambda: self.frames, "message": self._print})
        run_script = L.eval("(function(dofile) return function(path) dofile(path) end end)(dofile)")
        G.dofile = None
        self.co = run_script.coroutine(os.path.join(self.lua_dir, self.script))

    def frame(self) -> bool:
        if self.co is None:
            self.start()
        self.frames += 1
        try:
            next(self.co)
        except StopIteration:
            return self._end("the script returned")
        except Exception as exc:
            return self._end(f"the script stopped with an error: {exc}")
        try:
            ok = self.console.end_tick()
        except Exception as exc:
            return self._end(f"frame dropped: {exc}")
        if not ok:
            return self._end("frame thrown away: the game's memory moved under it")
        for ep, data in self.pending:
            try:
                ep.sock.sendall(data)
            except OSError as exc:
                self.log(f"send failed: {exc}")
        self.pending, self.taken = [], []
        return True

    def _end(self, reason: str) -> bool:
        self.ended = reason
        self.log(reason)
        return self._drop()

    def _drop(self) -> bool:
        """A frame that never happened: its memory is discarded, the lines it read go back to their connections."""
        self.console.abort_frame()
        for ep, line in reversed(self.taken):
            ep.buf = line + b"\n" + ep.buf
        self.taken, self.pending, self.co, self.L = [], [], None, None
        return False

    def stop(self) -> None:
        for ep in [*self.listeners.values(), *self.clients]:
            try:
                ep.sock.close()
            except OSError:
                pass
        self.listeners, self.clients = {}, []
        self.taken, self.pending, self.co, self.L = [], [], None, None

    def _discard(self, client: _Endpoint) -> None:
        client.sock.close()
        self.clients.remove(client)

    def _print(self, *args) -> None:
        self.said = " ".join(str(a) for a in args)
        self.log(self.said)

    def listen(self, port: int) -> str | None:
        """Opens the listener the script's socket.bind(port) gets, unless it is open; returns an error or None."""
        mapped = self.ports.get(port, port)
        if mapped not in self.listeners:  # a reloaded script gets the listener it already has
            try:
                s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
                if sys.platform == "win32":  # there SO_REUSEADDR would let another program take over the port
                    s.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
                else:
                    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                s.bind(("127.0.0.1", mapped))  # the script's 'localhost' is loopback only
                s.listen()
            except OSError as exc:
                return str(exc)
            self.listeners[mapped] = _Endpoint(s)
        return None

    def _bind(self, host=None, port=None):
        if error := self.listen(port):
            return None, error
        return self._endpoint(self.listeners[self.ports.get(port, port)]), None

    def _endpoint(self, ep: _Endpoint):
        def accept(_):
            # An open connection from an earlier script run comes back first; a peer that closed it is discarded.
            for client in list(self.clients):
                if _alive(client):
                    return self._endpoint(client), None
                self._discard(client)
            if not ep.ready():
                return None, "timeout"
            sock, _addr = ep.sock.accept()
            self.accepted += 1
            sock.setblocking(True)
            client = _Endpoint(sock)
            self.clients.append(client)
            return self._endpoint(client), None

        def receive(_):
            while b"\n" not in ep.buf:
                if not ep.ready():
                    return None, "timeout"
                try:
                    data = ep.sock.recv(65536)
                except OSError:
                    data = b""
                if not data:
                    return None, "closed"
                ep.buf += data
                if b"\n" not in ep.buf and len(ep.buf) > MAX_LINE:
                    self._discard(ep)
                    return None, "closed"
            line, _, ep.buf = ep.buf.partition(b"\n")
            self.taken.append((ep, line))
            return line

        def send(_, s):
            data = s.encode() if isinstance(s, str) else s
            self.pending.append((ep, data))  # written only if the frame stands
            return len(data)

        def settimeout(_, t):
            ep.timeout = t

        return self.L.table_from({"accept": accept, "receive": receive, "send": send, "settimeout": settimeout})

    def _memory_api(self, L, main_only: bool):
        c = self.console

        def domain(d):
            if main_only:
                return c.main_domain()
            return self.cur_domain if d is None else d

        def reader(n, order, signed):
            def read(addr, d=None):
                return int.from_bytes(c.read(domain(d), int(addr), n), order, signed=signed)
            return read

        def writer(n, order):
            def write(addr, value, d=None):
                c.write(domain(d), int(addr), (int(value) % (1 << 8 * n)).to_bytes(n, order))
            return write

        api = {}
        for bits in (8, 16, 24, 32):
            n = bits // 8
            for signed, p in ((False, "u"), (True, "s")):
                variants = [("", "little")] if n == 1 else [("", "little"), ("_le", "little"), ("_be", "big")]
                for suffix, order in variants:
                    api[f"read_{p}{bits}{suffix}"] = reader(n, order, signed)
            for suffix, order in ([("", "little")] if n == 1 else [("", "little"), ("_le", "little"), ("_be", "big")]):
                api[f"write_u{bits}{suffix}"] = writer(n, order)
        api["readbyte"], api["writebyte"] = reader(1, "little", False), writer(1, "little")

        def readbyterange(addr, length, d=None):
            data = c.read(domain(d), int(addr), int(length))
            return L.table_from({i: b for i, b in enumerate(data)})  # BizHawk: 0-based keys

        def usememorydomain(name):
            if c.has_domain(name):
                self.cur_domain = name
                return True
            return False

        api["readbyterange"] = readbyterange
        api["usememorydomain"] = usememorydomain
        api["getmemorydomainlist"] = lambda: L.table_from(c.domains())
        api["getcurrentmemorydomain"] = lambda: domain(None)
        return L.table_from(api)


def run(connector: str, lua_dir: str, console_factory, *, port: int, ready: dict, fps: float = 60.0,
        ready_timeout: float = 120.0,
        ports=None, stop: threading.Event | None = None, log=None, listening: threading.Event | None = None) -> None:
    stop = stop or threading.Event()
    log = log or logging.getLogger("lua").info
    try:
        console = console_factory()
        host = LuaHost(connector, lua_dir, console, ports=ports)
        # Listen before the game is ready: the client's first connect must not be refused. A refusal from both
        # localhost addresses raises a plain OSError that OoTClient and Zelda1Client never retry.
        if host.listen(port):
            raise HostError(f"pallago couldn't listen on port {port} for the game's client. "
                            "Another program may be using it; quit it and try again.")
    finally:
        if listening:
            listening.set()
    period = 1.0 / fps
    first = True
    try:
        while not stop.is_set():
            deadline = time.monotonic() + ready_timeout
            while not _ready(ready, console):
                if first and time.monotonic() >= deadline:
                    raise HostError("pallago couldn't find the game's Archipelago data in RetroArch's memory. "
                                    "Make sure RetroArch is running the patched game.")
                if stop.wait(0.5):
                    return
            first = False
            log(f"starting {connector}")
            host.start()
            next_at = time.monotonic()
            while not stop.is_set() and host.frame():
                next_at = max(next_at + period, time.monotonic())
                stop.wait(max(0.0, next_at - time.monotonic()))
            if stop.is_set():
                return
            # A reload is not a failure; the reason and the script's last words show why a link never forms.
            log(f"{connector} ended ({host.ended}; its last message: {host.said or 'none'}; "
                f"client connections accepted: {host.accepted}); reloading in 1 s")
            if stop.wait(1.0):
                return
    finally:
        host.stop()


def _ready(ready: dict, console: Console) -> bool:
    try:
        return is_ready(ready, console)
    except RetroArchError:
        console.abort_frame()
        return False


def serve(connector: str, lua_dir: str, rom: str, system: str, port: int, ready: dict, retroarch_port: int = 55355,
          listening: threading.Event | None = None) -> None:
    """Runs connector against RetroArch's system, with the port and ready check from the game's games/ file."""
    with open(rom, "rb") as f:
        data = f.read()
    ra = RetroArch("127.0.0.1", retroarch_port)
    run(connector, lua_dir, lambda: RetroArchConsole(ra, system, data), port=port, ready=ready, listening=listening)
