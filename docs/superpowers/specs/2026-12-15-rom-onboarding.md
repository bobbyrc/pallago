# ROM games as hands-off as Stardew Valley: design

Date: 2026-12-15. Status: approved 2026-12-15.

## Intent

Stardew Valley now sets itself up: the player presses Play by myself, agrees once, and pallago does
the rest, showing each stage on the Starting screen. ROM games still stop on a checklist when
RetroArch or its core is missing, and only Pokémon Emerald can start at all. This stream makes a ROM
game start the same way, and makes more ROM games startable.

## Goals

1. **RetroArch for players who have none.** When no usable RetroArch is installed, the Starting
   screen asks once (what will be downloaded, how big, and where), then downloads a pinned,
   size- and SHA-256-checked official RetroArch build into pallago's own data folder and uses it.
   A RetroArch the player installed always wins.
2. **The core installs itself.** The game's emulator core and its `.info` file are installed during
   the start, for whichever console the game runs on (today this needs a click on the checklist,
   and works only for mGBA).
3. **The ROM is patched during set-up**, shown as a stage, so Launch game only opens the game.
4. **Startable ROM games are data**: a table of game → console → core. It holds every GBA game that
   pallago's pinned Archipelago (e460ba5) runs through its BizHawk client, plus one second console.
5. The same stage/progress/fix pattern Stardew's recipe uses (`SetupStage`, `ProgressBar`, a failed
   step with one fix).

## Non-goals

- SNES games (they connect through SNI, not the BizHawk client; a different bridge).
- Games whose client writes into ROM or needs banked cartridge RAM (Super Mario Land 2), N64
  (Castlevania 64) and any console beyond the one chosen below.
- Pinning or checksumming cores: they keep coming from libretro's buildbot "latest", as today and as
  RetroArch's own core downloader does.
- Updating or removing a pallago-installed RetroArch from the app (it is one folder under pallago's
  data folder; a later "Remove" is cheap to add).
- The Library screen, `library.rs`, `LibraryGame` and `LibraryView` (the other stream). New games
  appear there through `play_supported`/`play_ready` with no Library change.
- Linux on ARM (no official build to pin): the step fails with "Install RetroArch, then try again".

## What exists and is kept

- ROM found in the Library's ROM folders, remembered per patch (`settings.roms`), checked with
  `play.py rom` against the patch's MD5.
- `play.py patch` patches any game whose Archipelago world registers a patch handler, so it needs no
  per-game change.
- Core download from buildbot, its `.info` from `info.zip`, deleting a stale `core_info.cache`
  (the RetroArch 1.22.2 `GET_STATUS` crash), `--appendconfig` for network commands so a player's
  config is never written, the double `QUIT`, `open -W -n -a` on macOS (issue #7).

## Approach

### 1. The game table (`play_checklist.rs`)

`supported_game(game, os)` keeps its name and meaning and reads a table instead of a match arm:

| Archipelago game                  | console          | core (file stem)    | core name |
|-----------------------------------|------------------|---------------------|-----------|
| Pokemon Emerald                   | Game Boy Advance | `mgba_libretro`     | mGBA      |
| Castlevania - Circle of the Moon  | Game Boy Advance | `mgba_libretro`     | mGBA      |
| Mario & Luigi Superstar Saga      | Game Boy Advance | `mgba_libretro`     | mGBA      |
| Yu-Gi-Oh! 2006                    | Game Boy Advance | `mgba_libretro`     | mGBA      |
| Pokemon Red and Blue              | Game Boy         | `gambatte_libretro` | Gambatte  |

These four are every world in e460ba5 whose BizHawk client has `system = "GBA"`. Their clients use
only the `ROM`, `EWRAM`, `IWRAM` and `System Bus` domains, which the bridge already maps.

`PlayGame` gains `console` (for the checklist's "plays Game Boy Advance games" line and the manual
fix "pick Nintendo - Game Boy Advance (mGBA)") and keeps `core_file` and `core_name`.
`platform::core_file(os)` becomes `core_file(os, stem)`.

**The second console: Game Boy (recommended), with Pokémon Red and Blue.** Candidates in e460ba5:

- Game Boy: Pokémon Red and Blue, Super Mario Land 2. Red and Blue reads `ROM` (header, seed and
  slot name in bank 3) and reads and writes `WRAM`, nothing else. Super Mario Land 2 writes into
  `ROM` and reads banked `CartRAM`, which RetroArch's memory commands can't do: out of scope.
- NES: Mega Man 2, Mega Man 3, Final Fantasy. `RAM`, `PRG ROM` and (Final Fantasy) battery `WRAM`,
  plus a `MEMORY_SIZE` request the bridge doesn't answer yet.

Either costs the same in the bridge (below). Game Boy is recommended because Pokémon Red and Blue is
one of Archipelago's most played games and the natural next game for a player who came for Emerald,
and its client touches the fewest memory domains. NES would add three less-played games and needs
`MEMORY_SIZE` and the battery-RAM mapping. **Owner decision 1** below.

Gambatte is the core because RetroArch's `GET_STATUS` reports the *core's* system id from its
`.info` (`game_boy` for Gambatte); mGBA also runs GB games but would report `game_boy_advance`, and
the bridge would map the wrong memory.

### 2. The bridge (`bridge/ra_bizhawk_bridge.py`)

- `SYSTEMS` gains `"game_boy": "GB"`; `DOMAINS` gains GB `WRAM` (0xC000), `HRAM` (0xFF80) and
  `System Bus` (0). shortcut: DMG WRAM only (one bank), which is all Red and Blue uses.
- **The `ROM` domain is read from the patched ROM file** (new `--rom <path>`, which pallago passes).
  RetroArch's memory commands see only the ROM banks currently mapped (on the Game Boy, 0x0000–0x7FFF),
  but BizHawk's `ROM` domain is the whole file, and Red and Blue reads its seed name at 0xFFDB.
  The file is what the core loaded and ROM never changes, so reading it is exact; a `ROM` write
  answers an error, as a read-only descriptor does today. GBA reads `ROM` the same way when `--rom`
  is given (same bytes as mGBA's mapping), so one code path serves both; without `--rom` the old
  mapping stays.

### 3. A RetroArch pallago installs (new `retroarch_install.rs`)

Pinned in that module (not `helper/pins.env`, which feeds the Python runtime build and would make
every installer rebuild it). RetroArch 1.22.2 stable from `https://buildbot.libretro.com/stable/1.22.2/`
(RetroArch publishes binaries only there; its GitHub releases hold source only). Sizes and SHA-256
measured 2026-12-15:

| OS      | file                                      | size        | SHA-256 (prefix) |
|---------|-------------------------------------------|-------------|------------------|
| macOS   | `apple/osx/universal/RetroArch_Metal.dmg` | 232,801,022 | `81b79121…`      |
| Windows | `windows/x86_64/RetroArch.7z`             | 202,509,078 | `b2139b1d…`      |
| Linux   | `linux/x86_64/RetroArch.7z`               | 179,361,448 | `7d62da9a…`      |

All are under the recipe download cap (256 MiB) and use the same in-memory `download_checked` and
`CommunityFetch::with_limit(MAX_RECIPE_DOWNLOAD)` path.

**Allow-list.** `download_checked` today accepts only GitHub release URLs. It gains exactly one more
source: `https://buildbot.libretro.com/stable/<version>/…`, still with size and SHA-256 required, and
the fetcher's redirect policy unchanged (buildbot answers directly, measured). **Owner decision 2.**

Where it goes: `<app data>/retroarch/`, unpacked into `retroarch.partial/` and renamed when complete,
with `installed.json` (version and SHA-256) written last; a folder without it is not used.

| OS      | unpack                                                                 | what runs |
|---------|-------------------------------------------------------------------------|-----------|
| macOS   | `hdiutil attach -nobrowse -readonly -mountpoint <tmp>`, `ditto RetroArch.app`, `hdiutil detach` (through the `Runner` seam) | `RetroArch.app` via `open -W -n -a`, as today (issue #7) |
| Windows | 7z, in process                                                          | `RetroArch-Win64\retroarch.exe` |
| Linux   | 7z, in process, then `RetroArch-Linux-x86_64.AppImage --appimage-extract` once (Runner), so no FUSE 2 is needed (Ubuntu 22.04+ lacks it) | `squashfs-root/AppRun` |

**7z needs a crate.** The zip crate can't read 7z, Linux has no 7z tool by default and Windows'
`tar.exe` can't be relied on for LZMA2. The smallest fix is the pure-Rust `sevenz-rust2` crate
(decompress only, default features off). The alternatives are worse: the Windows NSIS installer
(`/S /D=`) asks for admin and registers itself system-wide, and Linux has no other official archive.
**Owner decision 3.**

**Config, without touching a player's.** A pallago-installed RetroArch always starts with
`--config <app data>/retroarch/retroarch.cfg`, a file pallago writes before each launch: network
commands on (port 55355), `config_save_on_exit = "false"`, and `libretro_directory`,
`libretro_info_path`, `system_directory`, `savefile_directory`, `savestate_directory` and
`playlist_directory` all under `<app data>/retroarch/`. So its cores, info files and saves are
pallago's, identical on every OS, and it never reads or writes a player RetroArch's folders.
A player's own RetroArch keeps today's `--appendconfig` file and measured folders.

**Cores and info for it** go to `<app data>/retroarch/cores` and `/info`, by the same
`install_core`/`install_core_info` code. The `.info` file is installed even on Windows, where the
archive already bundles it (measured: `mgba_libretro.info` and `gambatte_libretro.info` are in it),
because the 1.22.2 crash makes a missing one fatal.

**Finding it.** `RetroArchPaths` gains the app data folder. `retroarch()` tries the chosen install,
then the usual places (unchanged), then pallago's own, last, so a player install wins.
`cores_dir`/`info_dir` return pallago's folders when the RetroArch is pallago's. The measured rows
in `platform.rs` and `retroarch-paths.yml` don't change; the new location is tested with the fake
disk like the others.

**Gatekeeper and SmartScreen.** pallago doesn't ship or sign this RetroArch. macOS: the 1.22.2 app is
signed by libretro's Developer ID and notarized (`spctl -a` → "accepted, Notarized Developer ID",
measured), and a file written by pallago's own HTTP client carries no quarantine attribute, so it
opens without a prompt. Windows: SmartScreen checks only files with the Mark of the Web, which
browsers add and a plain HTTP write does not. Neither is weakened: the SHA-256 pin is the trust check.

### 4. The start (`flows.rs` `flows_rom`, `app.rs` ROM part)

The SetUp step of a ROM game, in order, each a stage under the step:

1. Open the patch and find the ROM (as today). No ROM → fail with the existing Checklist fix.
2. No RetroArch → `StartAsk::InstallRetroArch { version, size, folder }`: "pallago needs RetroArch
   to run {game}. Download RetroArch 1.22.2 (222 MB) into {folder}?" with **Download and continue**
   and **Not now**. Then "Downloading RetroArch" (bytes), "Unpacking RetroArch" (unmeasured).
   Failure → the step fails with Retry and a plain cause ("pallago couldn't download RetroArch.
   Check your connection and try again."; a mismatch says the download wasn't the expected file).
3. No core → "Installing {core name}" (unmeasured): core and `.info`, no question (the player
   agreed to play this game; the core is what runs it). Failure → Retry, with the manual steps
   as today's message.
4. "Patching your ROM" (unmeasured): `play.py patch` into `<app data>/Games/`. The launch then uses
   that file (`PlayPlan.patched`), and its Patch step is marked done at once.

The view carries the stage in a new `StartView.setup: Option<RecipeProgress>` (marked
`// rom-onboarding:`), so Starting shows it with the same `SetupStage` the recipe uses. The old
checklist path (Play screen) keeps its rows; only the core row's text names the console.

### 5. Screens

- `Starting.svelte`: the InstallRetroArch question (the recipe Allow question's layout: what, size,
  folder), and the stage from `view.setup`. `SetupStage`/`ProgressBar` are reused unchanged.
- `Play.svelte`: the core row's line names the console. `PlayAlone.svelte`: no change expected.
- New `e2e/states.ts` states with screenshots: `starting-retroarch-ask`,
  `starting-retroarch-download`, `starting-core-install`, `starting-rom-patch`,
  `starting-retroarch-failed`.

## Files

- `play_checklist.rs` (table, `PlayGame.console`), `platform.rs` (core file per core, own install
  location), new `retroarch_install.rs` (pins, unpack, config), `play_supervisor.rs` (`--config` for
  an owned RetroArch, `--rom` to the bridge, `patched`), `flows.rs` + `flows_tests.rs` (ROM set-up
  stages, question), `app.rs` ROM block, `community.rs` (one allow-list entry), `api.rs`
  (`StartAsk::InstallRetroArch`, `StartView.setup`, marked), `Cargo.toml` (`sevenz-rust2`).
- `bridge/ra_bizhawk_bridge.py`, `test_bridge.py`, `make_test_rom.py`, `live_check.py`.
- `desktop/ui`: `Starting.svelte`, `Play.svelte`, `api.ts`, `lib/fake/*`, `e2e/states.ts`
  (marked blocks), screenshots.

## Tests and proof

- Core, against fakes: a start on a machine with no RetroArch asks once, downloads (FakeFetch with a
  fake pinned build), unpacks (fake `Runner`), installs the core, patches (FakeLauncher) and reaches
  ready with exactly one answer; "Not now" stops cleanly; a failed download and a checksum mismatch
  fail the step with Retry; a player install found is used and nothing is downloaded; a
  half-unpacked folder (no `installed.json`) is not used. 7z unpacking against a tiny fixture
  archive, including an entry that tries to escape. Per-OS paths and launch commands (`--config`,
  `open`, `AppRun`) as pure functions. The table: every row's core file per OS; every GBA
  BizHawk world of the pinned Archipelago is in the table (a helper test lists them, so a pin bump
  that adds one fails loudly).
- Bridge unit tests: GB system and domains, `ROM` reads from the file (bank-3 offsets), ROM write
  refused, GBA unchanged without `--rom`.
- Live (needs the owner's OK, see below): synthetic ROMs through the real bridge, real RetroArch
  1.22.2 and the real core, driven by **Archipelago's own game handler's `validate_rom`** for each
  newly supported game, plus the read, write and guarded-write checks `live_check.py` already does.
  `make_test_rom.py` gains a GB ROM (Red's header and seed name, a WRAM counter) and GBA variants
  carrying each game's name bytes. Every game verified only this way is listed in the report.
- `mise run test`, screenshots looked at in light and dark, CI green.
- Not provable here: the Windows and Linux downloaded RetroArch actually starting (CI runners have
  no display); the macOS one is checked on this Mac only if the owner allows (question 2).

## Decided 2026-12-15

1. **Second console: Game Boy with Pokémon Red and Blue** (the owner's choice).
2. **Allow-list approved** (coordinator): exactly `https://buildbot.libretro.com/stable/<version>/…`,
   https only, host and path prefix matched exactly, size and SHA-256 required, redirect policy
   unchanged. Tests show `download_checked` refuses buildbot URLs outside `/stable/` (such as
   `/nightly/`) and look-alike hosts. The unpinned core download from buildbot "latest" keeps its
   own path and does not go through this entry.
3. **`sevenz-rust2` approved** (owner): decompress only, default features off, with the same
   escaping-entry checks as zip.

Owner's answers:

- Live checks may start `/Applications/RetroArch.app` 1.22.2 with `--config` at a temp file,
  synthetic ROMs only. Its real `retroarch.cfg` is checksummed before and after; both go in the
  report, and a difference stops the work at once.
- The downloaded RetroArch 1.22.2 may run once from a temp folder with the same temp config; the
  folder is deleted afterwards.
- The owner has Pokémon Emerald, Pokémon Red or Blue, and at least one of the other three GBA games.
  Real runs find them through pallago's read-only Library matching (MD5 against the catalog) in the
  owner's ROM folders, read only; nothing leaves a per-run temp dir, nothing is committed, patched
  output is deleted, and the run uses a throwaway pallago data folder, never the owner's.
- Live runs: one at a time (port 55355), check nothing listens on it first, stop if the owner's own
  RetroArch is running, keep them short, stop only processes started, by PID.
