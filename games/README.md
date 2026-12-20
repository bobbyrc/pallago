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
  `client` names the game hook `helper/hooks/<client>.py`, whose `start(argv, rom)` function starts the
  game's own client; `ready_line` is the start of the line that client logs once it has reached the game.
- `"needs_sni": true`, only with `"link": "own"`, for a game whose own client is a native program
  that talks to the game through SNI (Secret of Evermore). `client` then names the program in the
  runtime (`<runtime>/<client>/<client>`, `.exe` on Windows); the app starts it beside pallago's SNI,
  in its own folder under pallago's data folder, and sends it `/connect`. In a dev checkout,
  `mise run setup` builds it into `helper/.dev/soeclient` (it runs `packaging/build_runtime.py --soeclient-only`).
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
  "base_checksums", "result_file_ending" }`. `handler` names the game hook `helper/hooks/<handler>.py`,
  whose `patch(game, patch_file, rom_bytes, output)` function is pallago's patcher (`oot` for Ocarina
  of Time). The checksums are the base ROMs' MD5s, and the ending is the patched game's.
- `connector`, the file name of the Archipelago Lua script (in Archipelago's `data/lua`) that pallago
  runs in its Lua host beside the game's own client. Only with `"link": "own"`, and always with `lua_host`.
- `lua_host`, how the Lua host (`bridge/ra_lua_host.py`) runs `connector`; required with it and allowed
  only with it: `{ "port", "ready": { "domain", "pointer" } }`.
  - `port`: the TCP port the script binds (`socket.bind`), 1024 to 65535. The host listens on it before
    the game is ready, so the client's first connect is never refused.
  - `ready`: how the host knows the game is running before it loads the script. `domain` is a BizHawk
    memory domain. Without `pointer`, the game is running once one byte at address 0 of `domain` can be
    read (The Legend of Zelda: `{ "domain": "RAM" }`). With `pointer` `{ "at", "within", "then" }`, the
    4-byte big-endian value at `at` must lie in `within`, `[low, high)`; each offset in `then` reads the
    next value at the last value minus `low` plus the offset, and checks it the same way. Ocarina of Time
    follows its two context pointers: `at` 1868900 (0x1C6E90 + 0x15D4) in `RDRAM`, `within`
    [2147483648, 2155872256] (0x80000000 to 0x80800000), `then` [0]. JSON has no hex, so the file
    holds decimals.
  - The host's memory map comes from `console`, through `LUA_SYSTEMS` in `helper/play.py` (`NES`,
    `Nintendo 64`); a console without one is refused.
- `finished_rom`, for a game whose ROM the player makes on the randomizer's website, not by a patch
  (Final Fantasy, Final Fantasy Mystic Quest). `made_from` is `settings` (the site makes the ROM and the
  player's settings file first; Final Fantasy) or `patch` (pallago shuffles first and the site makes the
  ROM last; Mystic Quest). `site` must start with `https://`; the step opens it only when the player
  presses its button, in their browser. pallago never uploads anything or fetches from the site.
  `about` is the sentence the drawer shows. `rom` says how to recognise the finished ROM:
  `extension`; `skip` (bytes before the ROM proper, 16 for an iNES header; a file whose title sits `skip` bytes early is refused as missing its header); `title_at` and `title`
  (ASCII text at `skip + title_at`); `name_at` and `name_length` (the player's name, UTF-8, NULs
  removed, stripped); `original_sizes` (sizes of the unrandomized ROM, refused by name); and, only
  with `made_from` `patch`, `patch_name`: `[entry, key]`, the YAML key in the patch zip that must
  equal the ROM's name.

Both readers refuse an unknown key, an unknown `format`, `link`, `core` or `base`, and a broken
`parts`.

## Game hooks

A game hook is one module in `helper/hooks/`, named by a game file's `client` or `patch.handler`. Its
name matches `^[a-z][a-z0-9_]*$`. `helper/play.py` loads it with `play.hook(name)`. Every name is optional:

- `start(argv, rom)`: starts the game's own client.
- `patch(game, patch_file, rom_bytes, output)`: patches a game Archipelago has no patch handler for.
- `address(player, address)`: the room address the client connects to, when it differs.
- `EXTRA_ARGS`: extra arguments for the client.
- `READY_LINE`: the ready line the hook logs itself; it must equal the file's `ready_line`.

Shared code (`PlayError`, `run_client`, `wait_for_retroarch`, `RETROARCH_COMMANDS`, `SHIM_DIR`) is in
`helper/hooks/__init__.py`. A hook never imports another hook or `play`, and it keeps its Archipelago
imports inside its functions.

## Adding a game

1. Add `games/<id>.json`.
2. Add `<id>` to `BUNDLED` in `game_files.rs`. A test fails if a file here is missing from it.
3. For a new core, add it to `CORES`. A game with its own client is one data file, one hook file
   `helper/hooks/<client>.py`, and one line in `BUNDLED`. A test fails if a hook file is named by no
   data file, or a name has no hook. A game whose Archipelago client talks to a Lua script needs
   `connector` and `lua_host` in its file, and no change to the Lua host.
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
- **Ocarina of Time and The Legend of Zelda run their Archipelago Lua script unchanged** in pallago's Lua
  host (`bridge/ra_lua_host.py`), not in BizHawk. Ocarina is patched by pallago, because Archipelago
  registers no patch handler for its `.apz5`. Its patched ROM stays decompressed (64 MiB), so RetroArch
  loads it as is. A real start of Ocarina of Time on Mupen64Plus-Next has patched the ROM, booted it,
  passed the context pointer check and linked to the room; an item reaching the game is untested,
  because that needs a loaded save.
- **Final Fantasy and Final Fantasy Mystic Quest are made on the randomizer's website.** Final Fantasy
  comes first there, with its settings file (`.yaml`) and ROM; Mystic Quest last, from the `.apmq` pallago
  makes. Their `finished_rom` key says how each is checked.

## Games pallago can't support, and why

A feasibility study of the Archipelago ROM games that normally need BizHawk found four that pallago can't
run with RetroArch today (issue #88). The Library lists them as "Not supported".

- **Super Mario Land 2** (Game Boy): its client patches game code in ROM banks on every tick, to grant items
  such as the Mushroom. No RetroArch core exposes ROM to writes through the network commands, and the
  patched ROM file can't be changed under a running core (`docs/superpowers/specs/2026-12-16-bridge-consoles.md`).
- **Adventure** (Atari 2600): its Lua connector hooks single CPU instructions (`event.onmemoryexecute`) and
  rewrites CPU registers in the middle of a frame. RetroArch has no command for either.
- **Landstalker**: its client is a separate Windows-only program that builds the ROM itself and reads the
  emulator's process memory.
- **The Wind Waker**: needs the Dolphin emulator and `dolphin_memory_engine`, not RetroArch.

What would change the answer: a RetroArch command for execution hooks or for raw ROM-bank access (the first
two), a client that runs on every OS (Landstalker), or a decision to support a second emulator (The Wind
Waker).
