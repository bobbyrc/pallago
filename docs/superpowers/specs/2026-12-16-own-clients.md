# ROM games that bring their own client: design

Date: 2026-12-16. Status: approved 2026-12-15.

## Intent

pallago starts ROM games hands-off when Archipelago runs them through its shared BizHawk client
(through pallago's bridge) and, after the wave's other streams, through SNI. Four ROM games in the
pinned Archipelago (e460ba5) use neither: each has its own client program. This stream finds out,
game by game, whether that client can run against RetroArch 1.22.2 without changing the emulator,
and makes the feasible ones start like the others.

## The games

`catalog.py roms` lists 21 games. Taking away the SNES games (`snes-sni`), the NES and N64 games the
BizHawk client runs (`bridge-consoles`: Mega Man 2 and 3, Castlevania 64), Super Mario Land 2 (out of
scope since rom-onboarding) and the games already startable leaves exactly the four in the brief:

| Game | Patch | ROM | Client |
|---|---|---|---|
| Links Awakening DX | `.apladx` | `.gbc` | `worlds/ladx/LinksAwakeningClient.py` |
| MegaMan Battle Network 3 | `.apbn3` | `.gba` | `MMBN3Client.py` + `data/lua/connector_mmbn3.lua` |
| Gauntlet Legends | `.apgl` | `.z64` | `worlds/gl/GauntletLegendsClient.py` |
| The Legend of Zelda | `.aptloz` | `.nes` | `Zelda1Client.py` + `data/lua/connector_tloz.lua` |

All four patch with `play.py patch` unchanged (each world registers a patch handler).

## Feasibility

| Game | How its client reaches the emulator | On RetroArch 1.22.2 | Cost | Real ROM here | Verdict |
|---|---|---|---|---|---|
| Links Awakening DX | RetroArch's own UDP network commands, directly (`VERSION`, `GET_STATUS` must say core `game_boy`, `READ_CORE_MEMORY`/`WRITE_CORE_MEMORY` at Game Boy addresses, `SHOW_MSG`). | Yes, no shim. Core: SameBoy, as the official setup guide says. Proven by the spike. | Small: a table row, the `Link::Own` path, a client entry in `play.py`. | No (the owner's LADX is Rev 2, the patch needs another revision's MD5). Synthetic only. | **Build now** |
| MegaMan Battle Network 3 | TCP JSON lines on localhost:28922 to a Lua script inside BizHawk. The Lua holds the game logic: it reads 0x434 bytes of flags, the slot name from ROM, decides when the game can take an item, and adds items by read-modify-write of RAM counters. | Yes, with a shim that pretends to be the Lua script (`bridge/ra_mmbn3_shim.py`), backed by RetroArch + mGBA. The GBA memory map is the one the bridge already uses. | Medium: about 250 lines of Python porting about 250 lines of Lua, plus tests. | **Yes** (MD5 matches the patch's). | **Build now** |
| Gauntlet Legends | RetroArch's UDP network commands, directly (`GET_STATUS`, `READ_CORE_RAM`/`WRITE_CORE_RAM`, which read the core's main RAM). | Yes, no shim. Core: Mupen64Plus-Next, as the guide says. Proven by the spike. | Small to medium: as LADX, plus one core option (below). | No (the owner has the PlayStation version). Synthetic only. | **Build now, owner decision 1** |
| The Legend of Zelda | TCP JSON lines on localhost:52980 to a Lua script, which holds the game logic: about 35 per-item routines that write the right RAM for each item, bonus items, shop flags, the triforce count, and messages drawn on screen. | Possible with a shim, not proven: NES memory through RetroArch is `bridge-consoles`' work, and on-screen messages become `SHOW_MSG`. | High: about 450 lines of Lua game logic to port faithfully, every item routine a place to go wrong. | No (the owner has Rev 1, the patch needs PRG0). Nothing could prove the port in a real game. | **Leave out** |

Why Zelda is left out: the port is the biggest of the four, and its correctness lives in the item
routines, which only a real game shows working. With no ROM the patch accepts, it would ship
unproven, and a wrong routine silently gives the wrong item or corrupts a save. It is a good
follow-up once someone can test it with a PRG0 ROM; nothing here blocks it later.

### Spike (RetroArch 1.22.2, pallago's pinned download, temp HOME, synthetic ROMs)

Run on this Mac on 2026-12-15 under the wave's live lock: RetroArch 1.22.2 from the pinned
`RetroArch_Metal.dmg` (SHA-256 matched pallago's pin), unpacked into a temp dir, started with
pallago's own config text pointing every folder into that temp dir, `HOME` a fresh temp dir, cores
from buildbot "latest" (arm64). Each probe drove **Archipelago's own client classes**, not a copy:

- **LADX, SameBoy**, synthetic CGB ROM (`make_test_rom.py`'s Game Boy ROM with a CGB flag and title
  "ZELDA"): `LinksAwakeningClient.wait_for_retroarch_connection()` accepted the core (`GET_STATUS`
  said `game_boy`), `reset_auth()` read the header at 0x0134, `read_memory_block` read WRAM bank 0
  (0xC000) and the switchable bank (0xD800) in 2 KiB blocks and HRAM (0xFF80, 0x80 bytes),
  `write_memory` at 0xDB95 read back, and the ROM's counter moved between reads. One limit: a
  single 8 KiB read timed out (as the bridge measured for mGBA at 4 KiB); the client's real reads
  are far smaller (its location block, 0x80 bytes of HRAM).
- **Gauntlet Legends, Mupen64Plus-Next**, synthetic N64 ROM (a header plus code that sets up the
  video registers and counts in RDRAM): `RetroSocket.status()` got `GET_STATUS PLAYING
  nintendo_64,...`, `READ_CORE_RAM` at the client's own addresses (0x3FC800) answered,
  `WRITE_CORE_RAM` read back, the counter moved. RDRAM comes back in the core's word order; the
  client was written against RetroArch, so it already expects that. A first ROM without video
  set-up never ended a frame, so RetroArch never polled its commands: a real game always sets up
  video, so this was the synthetic ROM, not RetroArch.
- **Core options from pallago's own file**: started with `--appendconfig` holding
  `global_core_options = "true"` and `core_options_path = <temp file>`; a second option in that file
  (`mupen64plus-cpucore = "pure_interpreter"`) showed up in a stack sample of the running core, so
  RetroArch read core options from pallago's file. No per-core folder was created for Mupen.
- MMBN3 needs no new RetroArch capability: it is mGBA and the GBA memory map the bridge uses and
  has proven live; its proof is the real-ROM run after the build.
- The owner's two RetroArch folders: same sorted listing (paths, sizes, mtimes) before and after
  (46,149 and 19 entries).

## Approach

### 1. The games table (`play_checklist.rs`)

The frozen `Link` enum and the sixth tuple element, exactly as the wave's interface says. Rows under
`// own-clients:` at the end of `GAMES`:

| Game | Console | Core stem | Core name | Downloader | Link |
|---|---|---|---|---|---|
| Links Awakening DX | Game Boy Color | `sameboy` | SameBoy | Nintendo - Game Boy / Color (SameBoy) | `Own` |
| MegaMan Battle Network 3 | Game Boy Advance | `mgba` | mGBA | Nintendo - Game Boy Advance (mGBA) | `Own` |
| Gauntlet Legends | Nintendo 64 | `mupen64plus_next` | Mupen64Plus-Next | Nintendo - Nintendo 64 (Mupen64Plus-Next) | `Own` |

`supported_game` returns them, so the Library shows them as startable with no Library change.
`platform::core_file(os, stem)` and the core and `.info` install already work for any stem; the
three cores are on libretro's buildbot for macOS (arm64 and x86_64), Windows and Linux (checked).
If `bridge-consoles` adds the same Mupen64Plus-Next mapping for Castlevania 64, the rows simply
share the stem; nothing in `platform.rs` should need to change.

### 2. The start (`play_supervisor.rs`, `app.rs`)

`PlayPlan` gains `// own-clients:` `pub own_game: Option<String>`, set by `app.rs` from the game's
row when its link is `Link::Own`. In `play()`, a plan with `own_game`:

- starts no BizHawk bridge (these clients don't use it, and its ports would only be in the way);
- starts the client as `play.py own <game> <address> <patched ROM>` instead of `play.py client`;
- watches for the same `LINKED_MARKER` as today (below), so `start()` and the link timeout are
  unchanged.

Everything else (patch, RetroArch with its config, the network config file, join, stop) is the
same code. Bridge games are untouched. `Link::Sni` stays "not supported yet" in my code paths.

### 3. The client entry (`helper/play.py own <game> <address> <rom>`)

One function per game, each starting Archipelago's own client headless the way its `launch()` or
`__main__` does, without its "patch and open the emulator" path (pallago already did both):

- **LADX:** `worlds.ladx.LinksAwakeningClient.launch("--nogui", "--connect", address,
  "--no-magpie")`. `--no-magpie` because Magpie (the tracker bridge) listens on all interfaces on
  port 17026; pallago keeps every listener on 127.0.0.1.
- **MMBN3:** the context and tasks of `MMBN3Client.py`'s `__main__` block (it has no `launch()`),
  minus its base-ROM check, which only guards its own patching. Its shim is started first, in a
  thread of the same process, so stopping the client stops the shim.
- **Gauntlet Legends:** `worlds.gl.GauntletLegendsClient.launch("--connect", address)` with the
  slot name in the address (`name@host:port`); otherwise the client asks for it on stdin.

The password comes from `PALLAGO_ROOM_PASSWORD`, as for the BizHawk client. The link marker: the
helper watches the client's own log for the line each prints once it has reached the game
(LADX "Connected to Retroarch", MMBN3 "Successfully Connected to GBA", GL "Connected to
Retroarch") and then prints `Running handler for <game>`, the line the supervisor already waits
for. So all per-game knowledge lives in the helper.

### 4. The MMBN3 shim (`bridge/ra_mmbn3_shim.py`)

Listens on 127.0.0.1:28922 for the client, one connection at a time, and does what
`connector_mmbn3.lua` (script version 4) does, through RetroArch's network commands (reusing the
`RetroArch` UDP class from `ra_bizhawk_bridge.py` by import, without changing that file):

- every second: read the client's line (the item list), answer one line with `playerName` (63 bytes
  at ROM 0x7FFFC0, read from the patched ROM file), `scriptVersion: 4`, `locations` (0x434 bytes
  from 0x02000000, keyed by hex address as the Lua does), `gameComplete`; and open the shortcuts as
  the Lua does;
- about ten times a second: the item state machine. When the game can take an item (not in a menu,
  transition, dialog, battle or the title screen) and the index in RAM (0x020000AE) is behind the
  client's list, give the next item. A give is a read-modify-write of RAM, so it runs with the game
  paused (the bridge's measured pause: from the first `GET_STATUS` that says PAUSED, memory stops
  changing), rechecks "can take an item" while paused, writes, and resumes. The Lua's on-screen
  message becomes `SHOW_MSG`.
- answers the client only once RetroArch answers with content loaded, so "Successfully Connected to
  GBA" means the game is really linked.

### 5. Gauntlet Legends' core option (owner decision 1)

Gauntlet's client, when it opens RetroArch itself, first writes `mupen64plus-CountPerOp = "1"` into
RetroArch's per-core options file in RetroArch's own folder, and puts the old file back on exit.
The setup guide doesn't mention it, but the client always does it, so the game evidently needs it.
pallago must not write into a player's RetroArch folder. The plan: for Gauntlet only, the
network config file pallago already passes with `--appendconfig` also says
`global_core_options = "true"` and `core_options_path = "<pallago data>/gauntlet-core-options.cfg"`,
a file pallago writes holding that one option. RetroArch then reads core options from pallago's
file for this session only; the player's own files are neither read nor written. The cost: during a Gauntlet
session a player's own Mupen64Plus-Next options (resolution and the like) are not applied either,
only that one option and the core's defaults. The same lines serve pallago's own RetroArch, since
`--appendconfig` is passed to both. The spike above proved RetroArch takes core options from that file.

## Owner decisions (decided 2026-12-15: 1a and 2a)

1. **Gauntlet Legends** (recommended first):
   a. Build it, with the core option set through pallago's session-only config as above.
   b. Build it without the core option (exactly what the setup guide says), accepting whatever the
      client's own launcher guards against.
   c. Leave it out of this wave (no real ROM here, so only synthetic proof either way).
2. **The Legend of Zelda** left out as above (recommended), or build the shim now knowing it can't
   be proven in a real game here.

## Non-goals

- Bundling BizHawk or any Lua-capable emulator, or changing an emulator.
- LADX's Magpie tracker bridge, and the clients' own "patch and open the emulator" paths.
- Writing anything into a player's RetroArch folders, including core options.
- Library, Home, routing and SNI code.

## Files

- `play_checklist.rs`: `Link` (the frozen interface), the sixth tuple element, three rows.
- `play_supervisor.rs`, `app.rs`: `own_game` in `PlayPlan`, the `Link::Own` branch of the link step,
  and (decision 1a) the Gauntlet lines in the network config, all marked `// own-clients:`.
- `helper/play.py` (+ `test_play.py`): `own` subcommand. `bridge/ra_mmbn3_shim.py` + `bridge/test_mmbn3_shim.py`.
- `packaging/build_runtime.py`: copy the shim beside the bridge.
- A helper test like the GBA one: every game in the pinned Archipelago that patches a ROM and whose
  client is neither the BizHawk client nor SNI is either in `GAMES` with `Link::Own` or on an
  explicit "left out" list, so a pin bump that adds one fails loudly.

## Tests and proof

- Rust, against `testing.rs` fakes: an own game's start runs no bridge, starts `play.py own <game>
  <address> <rom>`, links on the marker, and stops everything on Stop; bridge games unchanged; the
  table rows per OS. (Decision 1a: the network config of a Gauntlet start carries the two lines and
  the options file; other games' don't.)
- Helper: `play.py own` argument handling and the marker relay with a stub client; the pin-bump
  check above.
- Shim, against a fake RetroArch (UDP on 127.0.0.1) and a real client socket: the reply line's
  shape (playerName, scriptVersion, locations keys, gameComplete), an item given only when the game
  is itemable and only once, the pause around a give, zenny and frags clamped as the Lua does, no
  reply while RetroArch has no content.
- Live, one at a time under the lock, pallago's own RetroArch 1.22.2 in a temp HOME:
  synthetic ROMs for LADX (the real client's connection and memory reads) and Gauntlet (the real
  client's status and RAM commands); MMBN3 with the owner's real ROM, patched with a throwaway
  generated seed, through the shim and the real client against a local room: link, a location check
  reaching the room, and an item sent from the room arriving in game RAM.
- `mise run test`, CI green. No screen changes are expected, so no new screenshots.

## Decided 2026-12-15

1. **Gauntlet Legends: build it (1a)**, with `mupen64plus-CountPerOp = "1"` supplied through
   pallago's session-only `--appendconfig` and a pallago-owned core options file. Nothing is written
   to a player's own RetroArch folders, proven by a temp-HOME run that lists them before and after.
   It is listed with a synthetic check only.
2. **The Legend of Zelda: left out (2a)**, for the reason in the feasibility section. A port would
   be a `bridge/ra_tloz_shim.py` on 127.0.0.1:52980 reimplementing `connector_tloz.lua`'s item
   routines, bonus items, shop flags and triforce count against NES RAM (RetroArch's NES core
   memory map, which `bridge-consoles` measures), proven with a PRG0 ROM.
3. The MMBN3 shim binds 127.0.0.1 only and stops with the game on every exit path, tested against
   fakes. Mupen64Plus-Next's core mapping is shared with `bridge-consoles` (Castlevania 64): whichever
   merges second reuses the first's rather than keeping two.
