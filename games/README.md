# ROM games

Every ROM game pallago can start is one JSON file here, named by a kebab-case id
(`pokemon-emerald.json`). The app reads these files at build time
(`desktop/crates/pallago-core/src/game_files.rs`), the helper reads them at run time
(`helper/play.py`, from `games/` beside `helper/`, in the repository and in the packaged runtime),
and the screens' fake reads them too (`desktop/ui/src/lib/fake/fake.ts`). There is no other list.

## The format

```json
{ "format": 1, "game": "Pokemon Emerald", "console": "Game Boy Advance",
  "core": "mgba", "link": "bridge" }
```

- `format`: always `1`.
- `game`: the game's name exactly as Archipelago writes it in a patch file.
- `console`: the console as a player says it; the checklist shows it ("plays Game Boy Advance games").
- `core`: the RetroArch core's file stem. It must be one of the cores in `CORES` in
  `game_files.rs`, which holds each core's display name and its name in RetroArch's core downloader.
- `link`: how Archipelago's client for the game reaches RetroArch: `bridge` (the shared BizHawk
  client, through pallago's bridge), `sni` (the SNI client, through pallago's SNI) or `own` (the
  game's own client).

Optional keys, only where a game needs them:

- `client` and `ready_line`, both required with `"link": "own"` and allowed only with it.
  `client` names the start function in `OWN_CLIENTS` in `helper/play.py`; `ready_line` is the start
  of the line that client logs once it has reached the game.
- `"needs_sni": true`, only with `"link": "own"`, for a game whose own client is a native program
  that talks to the game through SNI (Secret of Evermore). `client` then names the program in the
  runtime (`<runtime>/<client>/<client>`, `.exe` on Windows); the app starts it beside pallago's SNI,
  in its own folder under pallago's data folder, and sends it `/connect`. In a dev checkout,
  `packaging/build_runtime.py --soeclient-only` builds it into `helper/.dev/soeclient`.
- `parts`, for a game whose base ROM Archipelago builds from several ROMs (SMZ3):
  `{ "module": "worlds.smz3.Rom", "roms": [ { "label", "options", "md5_constant" }, ... ] }`.
  Per ROM: the name a player understands, the Archipelago settings group whose `rom_file` it fills,
  and the name of the module's constant holding its MD5. The Library builds the base ROM with
  Archipelago's own code (`play.py base`) once it has found every part.
- `"base": "rom_file"`, for a world that builds its base ROM itself from its own `rom_file` setting
  (the NES games: a headerless ROM plus the world's own iNES header; Zillion, whose patcher reads that file). `play.py patch` points that
  setting at the player's ROM for the patch only.
- `core_options`, RetroArch core options pallago sets for this game's session only, as
  `{ "option": "value" }`. They go into a file next to pallago's network config and never into the
  player's RetroArch folders. Gauntlet Legends sets `mupen64plus-CountPerOp`, which its own client
  would otherwise set itself.
- `patch`, for a game whose patch file Archipelago can't patch itself: `{ "handler", "patch_file_ending",
  "base_checksums", "result_file_ending" }`. `handler` names pallago's patcher in `PATCHERS` in
  `play.py` (`oot` for Ocarina of Time). The checksums are the base ROMs' MD5s, and the ending is the
  patched game's.
- `connector`, the file name of the Archipelago Lua script (in Archipelago's `data/lua`) that pallago
  runs in its Lua host beside the game's own client. Only with `"link": "own"`.

Both readers refuse an unknown key, an unknown `format`, `link`, `core` or `base`, and a broken
`parts`.

## Adding a game

1. Add `games/<id>.json`.
2. Add `<id>` to `BUNDLED` in `game_files.rs`. A test fails if a file here is missing from it.
3. For a new core, add it to `CORES`. For `"link": "own"`, add its start function to `OWN_CLIENTS` (not for `needs_sni`).
4. Run `mise run test`. The helper tests check the files against the pinned Archipelago: every GBA,
   NES, N64 and SNI game it has must be here or left out with a reason in `helper/test_play.py`.

## Why some cores, and why some games are left out

- **Game Boy uses Gambatte, not mGBA.** RetroArch's `GET_STATUS` reports the core's system id, and
  the bridge maps memory by it.
- **Super Nintendo games run on bsnes-mercury.** It is the only core that lets SNI read the game,
  per the games' setup guides.
- **Kirby's Dream Land 3 and Yoshi's Island run on snes9x2010.** Their cartridges carry an extra chip
  (SA-1 and Super FX), and the bsnes cores crash RetroArch when SNI reads that chip's memory, which is why
  their setup guides call RetroArch incompatible. On snes9x2010 every region the two clients use can be
  read and written. Yoshi's Island needs the 1.0 ROM; Rev 1 is refused as the wrong version.
- **Zillion runs on Genesis Plus GX.** Its own client reads and writes the Master System's 8 KiB work RAM with
  RetroArch's `READ_CORE_RAM` and `WRITE_CORE_RAM`, at address 0; Genesis Plus GX serves that RAM there.
  The client waits for its `/sms` command before it looks for RetroArch; `play.py` types it once RetroArch
  answers, on every OS.
- **Secret of Evermore uses ap-soeclient,** a C++ client built from pinned source with
  `packaging/soeclient.patch` (see `AGENTS.md`). Archipelago has no Python client for it. The client
  reads the room's seed from the ROM through SNI before it logs in, and prints the ready line then.
- **Final Fantasy Mystic Quest is left out:** the pinned Archipelago has no patch handler for it.
- **Ocarina of Time and The Legend of Zelda run their Archipelago Lua script unchanged** in pallago's Lua
  host (`bridge/ra_lua_host.py`), not in BizHawk. Ocarina is patched by pallago, because Archipelago
  registers no patch handler for its `.apz5`. Its patched ROM stays decompressed (64 MiB), so RetroArch
  loads it as is. A real start of Ocarina of Time on Mupen64Plus-Next has patched the ROM, booted it,
  passed the context pointer check and linked to the room; an item reaching the game is untested,
  because that needs a loaded save.
