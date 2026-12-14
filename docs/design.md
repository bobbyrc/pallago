# Pallago: a one-download Archipelago client

Status: draft, 2026-12-09. The RetroArch bridge (milestone 0) is built and proven with Pokémon Emerald.
Updated 2026-12-12: the app is Rust and Tauri on macOS, Windows and Linux.

## Goal

A player on macOS, Windows or Linux downloads one app, installs an emulator, brings their own ROM,
and plays [Archipelago](https://archipelago.gg) multiworld seeds. Before Pallago, that took
building Archipelago from source with Python on a Mac, because the project ships no macOS release
(v0.6.8 has Windows and Linux assets only), and many games depend on BizHawk, which does not run
on macOS.

The app must provide:

- a native, polished client: connect to a room, chat, hints, items sent and received;
- a tracker: which locations are checked and which items arrived;
- everything else needed to play: patching the ROM, the game-specific client logic, SNI, and
  launching the emulator, but not the emulator or the ROM themselves.

Non-goals for v1: PC games (their mods talk to the server
themselves; the app is still useful to them as a text client and tracker), and per-game map trackers.

## How Archipelago clients work (background)

The server speaks JSON over a WebSocket ([network protocol](https://github.com/ArchipelagoMW/Archipelago/blob/main/docs/network%20protocol.md)).
For emulated games, a Python "game client" sits between the server and the emulator. It reads
emulator memory to detect checks (an "item collected" flag is set) and writes received items
into memory. How it reaches the emulator depends on the game. In the official repo at commit
`e460ba5` (26 emulated games):

| Path to the emulator | Games | macOS today |
|---|---|---|
| SNI, a bridge program for SNES | 9 (ALttP, SM, SMZ3, SMW, EarthBound, KDL3, FFMQ, Lufia II, Yoshi's Island) | Works: SNI ships a universal macOS build, used with RetroArch's bsnes-mercury core |
| RetroArch network commands, direct | 3 (Link's Awakening DX, Zillion, Gauntlet Legends) | Works |
| Dolphin memory engine | 1 (Wind Waker) | Probably works; unverified |
| Shared BizHawk client (`worlds/_bizhawk`) | 10 (Pokémon R/B and Emerald, Mega Man 2/3, Castlevania 64 and CotM, FF1, M&L Superstar Saga, Mario Land 2, Yu-Gi-Oh 06) | No BizHawk on macOS; **fixed by the bridge below** |
| Game-specific BizHawk Lua scripts | 3 (Ocarina of Time, MMBN3, Adventure) | No; out of scope for v1 |

## Architecture

```
┌──────────────── Pallago (Tauri app) ────────────┐
│  Svelte screens in a Tauri window                │
│  pallago-core (Rust)                             │
│   • Archipelago protocol client  ──────────── WebSocket ──► Archipelago server
│   • tracker state, chat, hints, patch & launch   │         ▲
│   • supervises the sidecar processes below       │         │ (second connection, same slot)
│                                                  │         │
│  Bundled Python 3.13 + pinned Archipelago source │         │
│   • game client, headless (--nogui) ──────────────────────┘
│        │ BizHawk connector protocol (TCP 43055)  │
│   • RetroArch bridge (bridge/)                   │
│        │ RetroArch network commands (UDP 55355)  │
│   • SNI binary (SNES games)                      │
└──────────────────────────┬───────────────────────┘
                           ▼
                   RetroArch (user-installed) + user's ROM
```

### Decisions

1. **Reuse Archipelago's Python, don't port it.** Game logic (patching, memory layouts, item
   delivery) lives in hundreds of per-game Python modules that change every release. The app
   bundles a pinned Archipelago release and runs its existing clients headless. A rewrite would
   never catch up.

2. **The native UI is its own Archipelago client.** The server allows several connections per
   slot, and a connection can declare itself `Tracker` or `TextOnly` (protocol `tags`). The app
   opens one of these for chat, hints, received items and checked locations, while the
   headless Python client handles the game. The UI never parses Python logs or reaches into
   Python state, and the client-and-tracker part works for PC games with no sidecar at all.
   The tracker builds on the server's DataPackage (item and location names by ID), `slot_data`,
   and the location check stream.

3. **RetroArch replaces BizHawk through a bridge** (milestone 0, done: see the next section).

4. **Python stays Python for now.** The bridge is about 270 lines of standard-library Python and
   runs in the bundled interpreter. Porting it to Rust buys nothing while the Python runtime stays,
   which decision 1 requires.

5. **Bundle a standalone Python, not Kivy.** Clients run with `--nogui`, so Kivy, KivyMD and
   pyshortcuts are left out (pycairo, which one of them pulls in, did not even build here). Use a
   relocatable CPython 3.13 from python-build-standalone per target: universal2 on macOS, x86_64 on
   Windows (`python/python.exe`) and x86_64 glibc on Linux. `packaging/build-runtime.sh` (or
   `.ps1`) builds it for the OS it runs on, with binary wheels only and `_speedups` compiled for
   the target. Archipelago rejects 3.14+ on macOS, and the Emerald world needs `pkg_resources`, so
   pin `setuptools<81`.

6. **Bind everything to localhost, except a game the player chose to host on this computer.**
   Archipelago's server listens on all interfaces by default (it printed the public IP during
   testing), and RetroArch's network RetroPad listens on all interfaces. Any server or remote
   input the app starts gets `--host 127.0.0.1` or the equivalent. The one exception is the
   server behind "Host a game → On this computer" (`helper/host.py serve`): friends must reach it, so
   it binds all interfaces, only after the player picks that option, with an optional password
   and plain words about same-network play and port forwarding. It stops when the app quits.
   Tests still bind it to 127.0.0.1. See `superpowers/specs/2026-12-12-host.md`.
   The second exception is RetroArch's network commands (UDP 55355), which Play turns on and
   which have no bind option, so they listen on all interfaces; the user accepted that on
   2026-12-12 because it only reaches the local network. See `superpowers/specs/2026-12-12-play.md`.

## The RetroArch bridge

`bridge/ra_bizhawk_bridge.py` listens where BizHawk's Lua connector would (TCP 43055–43059,
newline-delimited JSON, script version 1). It answers the same requests by translating them into
RetroArch network commands. The 10 shared-BizHawk games use only a small interface (`read`,
`write`, `guarded_read`, `guarded_write`, `lock`) on named memory regions such as `"System Bus"`,
`"ROM"` and `"EWRAM"`. So the bridge needs a memory map per console, not per game.

### Measured behaviour (RetroArch 1.22.2, mGBA core, Apple Silicon)

- RetroArch answers network commands **once per video frame** (16.5 ms per round trip). Every
  command that has arrived by then is answered against **the same frame**, whether the commands
  came in one datagram or several.
- One `READ_CORE_MEMORY` returns up to 2048 bytes; 4096 times out. The bridge uses 1024-byte chunks.
- mGBA exposes the GBA bus at its real addresses: ROM at `0x08000000`, EWRAM at `0x02000000`,
  IWRAM at `0x03000000`. ROM is read-only (`-1 descriptor data is readonly`), and reading
  unmapped addresses fails with `-1 no descriptor for address`.
- `PAUSE_TOGGLE` takes effect late: a `GET_STATUS` sent right after can still say `PLAYING`, and
  one more frame runs. From the first reply that says `PAUSED`, memory stops changing. Resuming
  lags the same way.

### Consistency

The Lua script runs a whole request batch between two frames, so a guard ("only write if the
player is still in the overworld") and its write are atomic. The bridge matches this:

- **Reads:** every read in a batch, plus a `GET_STATUS`, goes out together. One frame, one
  consistent snapshot (verified: two same-frame reads of a nonstop counter are equal).
- **Guarded writes:** pause, wait until `GET_STATUS` says `PAUSED`, re-check the guards on the
  frozen frame, write, unpause, and wait until `PLAYING`. That's about 58 ms, only when an
  item is delivered. Unguarded writes go out in one frame without pausing.
- A failed guard repeats its response for the rest of the batch, like the Lua script.
- Unmapped reads return zeros, so every GBA handler can probe its own offsets while the client
  searches for the right one. This follows what BizHawk is believed to do (unconfirmed).
- A READ after a WRITE in one batch is rejected, since the bridge would return pre-write data.
  Archipelago's helpers never build such batches.

An Emerald-shaped poll (2 reads and 3 guarded reads) takes 66 ms, inside the client's 125 ms interval.

### Evidence

- `bridge/test_bridge.py`: 11 tests drive Archipelago's own `worlds/_bizhawk` functions against a
  fake RetroArch (domain mapping, chunking, guard semantics, pause around guarded writes,
  read-only ROM, no content loaded). Run with `AP_SRC=/path/to/Archipelago python3 -m unittest test_bridge`.
- `bridge/live_check.py` with `bridge/make_test_rom.py`: the same functions against a real
  RetroArch running a homemade 64 KiB ROM that counts nonstop in EWRAM. No commercial ROM needed.
- End to end with a real Emerald seed (a 1-player seed, local server, unmodified BizHawk Client
  0.6.9): the Emerald handler validated the patched ROM and authenticated. A server-sent Rare
  Candy appeared in game ("A received one RARE CANDY!"). Setting the Route 102 item flag in
  memory produced "Bridge found their HM01 Cut (Route 102 - Item)" on the server. The run used
  RetroArch's network RetroPad (UDP 55400) to get through the intro with no keyboard, the basis
  for automated smoke tests.

### Known gaps

- **Castlevania: Circle of the Moon and Mario Land 2** write to ROM, which mGBA refuses. Options:
  ask the core for writable ROM, or upstream a change so those clients write to RAM. Unsolved.
- Only GBA is mapped. GB (Pokémon R/B, Mario Land 2), NES (Mega Man 2/3, FF1) and N64
  (Castlevania 64) need domain tables and a check of what each core exposes.
- `LOCK`/`UNLOCK` are no-ops, which is safe because every batch is already atomic. No current
  client relies on locking across batches.
- The bridge follows RetroArch 1.22.2's behaviour (chunk limit, pause lag). Test each RetroArch
  release before claiming support.

## Player flow (v1)

1. First launch: the app finds RetroArch (or links to it) and installs the needed cores through
   RetroArch's core downloader.
2. The player opens a patch file (e.g. `.apemerald`). The app asks once for the matching ROM,
   checks its MD5 against the world's expected hash, and patches it with Archipelago's own
   `Patch.create_rom_file`.
3. The app launches RetroArch with the right core, the patched ROM, and an appended config that
   turns on network commands (`--appendconfig`; the player's own config is untouched).
4. The app starts the matching headless client (BizHawk Client with the bridge, the SNI client
   with SNI, or a game's own client) and connects its own UI client to the room.
5. The player plays. The app shows items, hints, chat and the tracker, and surfaces sidecar
   failures in plain language.

## Distribution

- macOS: Developer ID signing, hardened runtime and notarization for the app, the embedded Python
  and SNI. `packaging/sign-macos.sh` signs any built app, one Mach-O at a time and never with
  `--deep`; Tauri's own signing stays off. `packaging/notarize.sh` notarizes and staples an `.app`
  or a signed `.dmg`. Updates through the Tauri updater, later.
- Windows: Azure Artifact Signing (formerly Trusted Signing) in the release job, off until its
  certificate profile exists; until then the NSIS installer ships unsigned. Linux: unsigned, with
  published SHA-256 checksums.
- One app release per pinned Archipelago release, with user-installable `.apworld` files
  (community games) in a user folder.
- Licensing: Archipelago, SNI, Kivy and the checked per-world licenses are MIT; nothing GPL is
  bundled. PopTracker is GPL-3.0, so the tracker is our own. Talk to the Archipelago maintainers
  before shipping, and don't call the app "Archipelago": Homebrew's `archipelago` cask is an
  unrelated terminal app.
- Long term, offer the bridge upstream as a RetroArch backend for `worlds/_bizhawk`. It helps
  Linux and Windows RetroArch users too and removes our biggest maintenance burden.

## Milestones

0. **RetroArch bridge**: done (this commit).
1. **Headless bundle:** a minimal native shell that starts bundled Python, Archipelago, the bridge
   and SNI, and plays Emerald end to end with no terminal.
2. **Native client:** Native protocol client with connect, chat, hints, and received and sent items.
3. **Tracker:** location lists per region from the DataPackage, checked state, hint status.
4. **Patch and play:** ROM picker with hash check, patching, RetroArch launch and config.
5. **More systems:** GB, NES and N64 domain maps; a decision on the ROM-writing games.
6. **Ship:** signing, notarization, updates, a beta with real players.
7. **Cross-platform:** the Rust and Tauri app replaces the Swift app on macOS and adds Windows and Linux (2026-12-12).

## Open questions

- Does the Dolphin route (Wind Waker) work on macOS end to end, given Dolphin's signing needs?
- Should SNES games also go through the bridge model (one emulator transport) or stay on SNI?
- Which Archipelago release to pin first, and how fast to follow new ones?

<!-- overlay: -->
## Stream overlay (2026-12-13)

Four OBS widgets served by Pallago itself on `127.0.0.1`, fed by the session it already tracks:
item cards, a multiworld map, a stuck meter and a recap. The design is
[`superpowers/specs/2026-12-13-stream-overlay-design.md`](superpowers/specs/2026-12-13-stream-overlay-design.md),
the feed is [`overlay-feed.md`](overlay-feed.md). The only new messages to the room are data
storage reads (`Get`, `SetNotify`) of each player's client status, for who has finished.
