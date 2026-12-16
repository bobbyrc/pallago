# More consoles through the BizHawk bridge (NES and N64): design

Status: approved 2026-12-15.

Stream `bridge-consoles` of the 2026-12-16 wave. Builds on `2026-12-15-rom-onboarding.md`.

## Intent

pallago starts ROM games hands-off through RetroArch and `bridge/ra_bizhawk_bridge.py`, which
pretends to be BizHawk's Lua connector so Archipelago's unmodified BizHawk game clients run. Today
that covers Game Boy Advance and Game Boy. This stream adds every remaining BizHawk-client game in
the pinned Archipelago (e460ba5) that the bridge can serve honestly, without modifying the emulator.

## What the pinned Archipelago has, and what this stream does with it

| World        | Game               | System | In `catalog.py roms`? | Decision |
|--------------|--------------------|--------|-----------------------|----------|
| `mm2`        | Mega Man 2         | NES    | yes (`.apmm2`)        | **add**  |
| `mm3`        | Mega Man 3         | NES    | yes (`.apmm3`)        | **add**  |
| `cv64`       | Castlevania 64     | N64    | yes (`.apcv64`)       | **add**  |
| `ff1`        | Final Fantasy      | NES    | no: no patch file; the ROM comes from the FFR website | out (brief: only if listed) |
| `marioland2` | Super Mario Land 2 | GB     | yes (`.apsml2`)       | out (re-checked, below) |

Gauntlet Legends (`worlds/gl`) has its own client (`GauntletLegendsClient.py`), not the BizHawk one,
so it stays with the own-clients stream.

**Super Mario Land 2, re-checked cheaply:** its client still writes into `ROM` on every tick
(`worlds/marioland2/client.py` lines 160–212: it patches game code at runtime to grant items such as
the Mushroom and Pipe Traversal). RetroArch's memory map marks ROM read-only, and pallago's patched
ROM file can't be changed under a running core. The 2026-12-15 conclusion stands; no workaround.

## Evidence (spikes run 2026-12-15 on pallago's own RetroArch 1.22.2)

Run with pallago's own install code (`retroarch_install::install`, `platform::install_core`,
`install_core_info`, `write_config`) into a temp folder, RetroArch started directly with `HOME` set to
a temp dir, synthetic ROMs only, one run at a time under `/tmp/pallago-live.lock`.

- **NES, FCEUmm** (`fceumm_libretro`): `GET_STATUS PLAYING nes,…`. `READ_CORE_MEMORY 0` is the 2 KiB
  CPU RAM (a counter the synthetic ROM increments at `$00` moved between reads); `0x6000` is battery
  WRAM; `0x8000`–`0xFFFF` (PRG ROM) answers `-1 no descriptor`. So `RAM` maps to core address 0 and
  `PRG ROM` must come from the patched file, as `ROM` already does for GB.
- **N64, Mupen64Plus-Next** (`mupen64plus_next_libretro`): `GET_STATUS PLAYING nintendo_64,…`. RDRAM
  is at core address 0 (mirrored at `0x80000000` and `0xA0000000`). **Byte order differs from
  BizHawk:** the synthetic ROM stored the word `0x11223344` at RDRAM `0x200`, and
  `READ_CORE_MEMORY 200 4` answered `44 33 22 11`. The core keeps each 32-bit word in host
  (little-endian) order; BizHawk's `RDRAM` domain is big-endian bytes. So BizHawk address `a` is core
  address `a ^ 3`. Reads and writes work; the counter moved.
  (Making the synthetic ROM run took two fixes worth recording: the core's built-in boot jumps to the
  header's entry point, ROM `0x1000`, not to the boot code at `0x40`; and it leaves `VI_V_INTR` at
  1023, so no frame ever ends until the program sets the video interrupt line below `VI_V_SYNC`.)
- The owner's ROM folder has Mega Man 2 (USA) and Mega Man 3 (USA), both matching the worlds' MD5s
  after the 16-byte iNES header (the Library already strips it). There is no N64 folder, so
  Castlevania 64 gets a synthetic run only.

## Goals

1. Mega Man 2 and Mega Man 3 start from pallago on FCEUmm, and their clients work through the bridge.
2. Castlevania 64 starts on Mupen64Plus-Next, with the bridge translating RDRAM byte order.
3. A pin bump that adds or changes an NES or N64 BizHawk game fails a helper test loudly.

## Non-goals

- Final Fantasy (not a patch game) and Super Mario Land 2 (writes ROM).
- NES battery `WRAM` and other NES/N64 domains no client in the pin uses (`CHR`, `PPU Bus`,
  `System Bus`, N64 `SRAM`/`EEPROM`). The bridge answers them with its existing
  "unsupported memory domain" error.
- A `Link` enum: every new game is `Link::Bridge`'s behaviour, so this stream adds no enum (per brief).
- Pinning cores (they still come from the buildbot's "latest").
- Any Library, Home, routing or SNI change.

## Approach

### 1. Bridge (`bridge/ra_bizhawk_bridge.py`)

- `SYSTEMS` gains `"nes": "NES"` and `"nintendo_64": "N64"`.
- `DOMAINS` gains `("NES", "RAM"): 0x0000` and `("N64", "RDRAM"): 0x0000`.
- **Domains served from the patched file** generalise from "`ROM`" to: `ROM` (whole file; GBA, GB,
  N64 `.z64`, which is big-endian like BizHawk's N64 `ROM` domain) and, on NES, `PRG ROM` = the file
  after the 16-byte iNES header (and a 512-byte trainer if flag 6 bit 2 says so), `16 KiB × header[4]`
  long. shortcut: iNES 1.0 sizes only; NES 2.0's extended size byte is ignored (MM2/MM3 are 256 KiB).
- **`MEMORY_SIZE`** (the request MM2/MM3's `validate_rom` sends first): answered with the length of
  a file-served domain; any other domain gets an `ERROR`, which the clients treat as "not this game".
  shortcut: no RAM-domain sizes until a client asks for one.
- **Word-swapped systems** (`SWAP32 = {"N64"}`): a read of `[a, a+n)` reads the aligned span
  `[a & ~3, (a+n+3) & ~3)` and reverses each 4-byte word before slicing; a write is split into the
  partial head word, the whole middle words (one chunked command, each word reversed) and the partial
  tail word, each partial run sent reversed at core address `(last byte) ^ 3`. Guards use the read
  path, so they compare big-endian bytes like BizHawk.

### 2. Games table (`desktop/crates/pallago-core/src/play_checklist.rs`)

Rows appended at the end of `GAMES` under `// bridge-consoles:`, five-tuple as today (no `Link`):

| Archipelago game | console       | core stem          | core name        | downloader name |
|------------------|---------------|--------------------|------------------|-----------------|
| Mega Man 2       | NES           | `fceumm`           | FCEUmm           | Nintendo - NES / Famicom (FCEUmm) |
| Mega Man 3       | NES           | `fceumm`           | FCEUmm           | Nintendo - NES / Famicom (FCEUmm) |
| Castlevania 64   | Nintendo 64   | `mupen64plus_next` | Mupen64Plus-Next | Nintendo - Nintendo 64 (Mupen64Plus-Next) |

Console names match the Library's labels (`desktop/ui/src/lib/platforms.ts`). FCEUmm and
Mupen64Plus-Next are chosen because they report the system ids the bridge maps (`nes`,
`nintendo_64`), expose the needed memory, and are on the buildbot for macOS, Windows and Linux
x86_64. No `platform.rs` change is needed: `core_file`, `core_download_url` and `core_info_file`
already work from the stem (checked by a unit test on the new rows). `supported_game` is unchanged,
so the Library shows the three games as startable with no Library change.

### 3. Helper table check (`helper/test_play.py`)

A new test class, beside `GamesTableTest` (which stays as is): every world in the pinned Archipelago
whose BizHawk client has `system = "NES"` or `"N64"` must have a row with console `NES` /
`Nintendo 64`, except a named list with reasons (`Final Fantasy`: no patch file). A pin bump that
adds such a game, or a row for a game that vanished, fails with a message naming it.

## Files

- `bridge/ra_bizhawk_bridge.py`, `bridge/test_bridge.py`, `bridge/make_test_rom.py` (forms `mm2`,
  `mm3`, `cv64`), `bridge/live_games.py` (the same three, including an RDRAM byte-order check).
- `desktop/crates/pallago-core/src/play_checklist.rs` (rows and a test).
- `helper/test_play.py` (the NES/N64 table check).
- `helper/play.py` `patch()` (added during implementation, approved 2026-12-15): Mega Man 2 and 3
  patches are diffs against the world's own `get_base_rom_bytes()`, which takes the headerless ROM
  (the MD5s pallago checks) and prepends the world's own iNES header. Feeding the player's bytes in as
  `source_data`, as GBA and GB do, produced an output with no header. For `.nes` patches, `patch()`
  now writes the ROM to a temp file, points the world's `rom_file` setting at it so the world builds
  its own base, and removes that override afterwards so Archipelago's host.yaml autosave never keeps
  the dead temp path. shortcut: only `.nes` goes this way.
- This spec.

## Found during implementation

- pallago's own RetroArch on macOS creates `~/Library/Application Support/RetroArch` and folders
  under it (`config`, `database/rdb`, `cht`, `overlays/keyboards`, `shaders`, `assets`, `autoconfig`),
  all empty. `config` is created by `frontend_darwin_get_env` (RetroArch v1.22.2
  `frontend/drivers/platform_darwin.m`) before any `--config` file is read, so no config key or launch
  option prevents it. Not worked around; reported as a draft issue.

## Tests and proof

- Bridge unit tests (fake RetroArch): NES system mapping and `RAM`; `PRG ROM` from file skips the
  header (and a trainer); `MEMORY_SIZE` for `PRG ROM` and `ROM`, `ERROR` otherwise; N64 `RDRAM`
  read and write with byte swapping at unaligned starts and lengths, and a guarded write on RDRAM.
- Rust: `supported_game` for the three games (core file per OS, console, downloader).
- Helper: the NES/N64 table check.
- Live, synthetic: for each game, `make_test_rom.py <game>` on pallago's own RetroArch with the chosen
  core, `live_games.py <game>`: Archipelago's handler search picks the right game through
  `validate_rom`, a RAM round trip, the counter moves (and for CV64, `0x11223344` reads back in order).
- Live, real ROM: Mega Man 2 and Mega Man 3 from the owner's folder (read only, copied into a temp
  dir), patched with a generated `.apmm2`/`.apmm3` through `helper/play.py`, then `live_games.py`'s
  handler check. Castlevania 64: synthetic only (no ROM).
- `mise run test` green; owner's RetroArch folders compared before and after (metadata listing).

## Owner decisions

None needed. One choice is recorded for the coordinator: **cores**. Recommended: FCEUmm for NES and
Mupen64Plus-Next for N64 (both verified above). The alternatives were Mesen or Nestopia for NES (same
`nes` system id, not spiked; FCEUmm is RetroArch's long-standing NES default) and ParaLLEl N64
(not spiked; Mupen64Plus-Next is RetroArch's default N64 core and is the one verified).
