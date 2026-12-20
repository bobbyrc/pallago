# Community games in pallago

Can pallago use each game on the community list? For every world it would offer, `tools/community-check` downloads
and verifies the file as pallago does, installs it into a fresh worlds folder, and, inside a Podman container with no
network, loads it in pallago's pinned Archipelago, reads its options, writes a player file with default options,
generates a one-player game, serves it and connects to it the way pallago's client does, and starts the tracker. No
game was run. How it works and how it stays safe: `tools/community-check/README.md`.

To repeat it (about 40 minutes with 2 jobs on a 4-CPU Podman machine):

```sh
mise run setup
mise run community-check -- --out /tmp/community-check.json
uv run --no-project --python 3.13 python tools/community-check/check.py report /tmp/community-check.json
```

The tables below are that `report` output for the run of 2026-12-20. Every world on the list was checked, including
the 58 marked after dark and the 175 marked unready, which pallago's list hides by default.

## Classes

- **a**: the world itself is broken, or needs what the sandbox can't have: a ROM or the game's own files, the
  network, other players in the room, more memory, or user content. Not pallago's to fix.
- **b**: written for another Archipelago version than pallago's pinned 0.6.9 (removed APIs, older Python bytecode,
  newer option rules).
- **c**: caused by pallago: its picking, install, helper or runtime. Findings below; none is fixed here.

## Class c findings

1. **pallago refuses world files whose package name has a hyphen; Archipelago loads them (9 worlds).**
   `community::inspect` requires the top-level folder to be letters, digits and `_`, so install fails with
   "Couldn't load: not a valid game file." Archipelago imports a world with
   `importlib.import_module(".<file name>", "worlds")`, which accepts a hyphen. Evidence: each of the 9 files, placed
   in the worlds folder under its own package name, is listed by `catalog.py games` with its game and no error
   (`mm-recomp` → "Majora's Mask Recompiled", `vardrain--`, `noita-killsanity`, `p5r-luigiarc`, ...). Two of them
   (`spyro-aht`, `twwhd-apworld-main`) would then fail on finding 4.
2. **pallago's Archipelago user folder has no `data` folder (1 world: ffxiv).** When Archipelago's own install is
   read-only, `Utils.user_path` copies `Players`, `data/sprites` and `data/lua` into the user folder. pallago's
   helpers set `Utils.user_path.cached_path` to `PALLAGO_AP_USER_DIR` directly, which skips that. ffxiv writes
   `Utils.user_path("data", "ffxiv_rule_data.json")` and fails to generate with "No such file or directory:
   '<user>/data/ffxiv_rule_data.json'". The same check with the `data` folder created first passes every stage.
   The dev helper is not affected (its user folder is the Archipelago checkout).
3. **The list offers 31 worlds for games pallago's Archipelago already includes.** `community::releases` doesn't
   leave them out, so the player can install, say, `pokemon_emerald` or `stardew_valley`, and Archipelago never
   loads the file: its built-in world of the same folder name wins. For 23 of them pallago then says "Archipelago
   already includes <game>, so this copy isn't used." For the 8 without a game in `archipelago.json` (ahit,
   jakanddaxter, kh1, landstalker, osrs, shapez, witness, yugioh06) it can only say "Archipelago didn't load this
   file."
4. **7 worlds import, on load, a package pallago leaves out of its runtime.** `helper/dev.py`'s
   `SKIPPED_REQUIREMENTS` drops game-client packages; `dolphin_memory_engine` (chibi_robo, lsw3, luigismansion,
   metroidprime, pokepark) and `pymem` (rune4, twwhd) are imported at load by these worlds, which then fail with
   `ModuleNotFoundError`. A standard Archipelago install has both. This follows from a deliberate decision, so it
   may be accepted, but these games can't be used in pallago at all.
5. **2 worlds are over pallago's 64 MB download limit** (nothing_archipelago 69 MB, henry 115 MB). By design
   (`MAX_WORLD_SIZE`), listed for completeness.

No problem was found in pallago's picking (each world's version, including the fallback to older versions when the
newest file changed), in `catalog.py options`/`write`, `host.py inspect`/`generate`/`serve`, or in the handshake:
every world that loaded and generated also served and accepted pallago's `Connect`.

## Notes

- **Tracker:** no community game gets a tracker. `availability_helper` has adapters only for pallago's own ROM
  games, so it answers `no_adapter` for all 899 that got that far, as designed.
- **Sandbox, not the world:** 4 worlds reach the internet while loading or generating (beat_saber, codeforces,
  lol, sm64hacks); they would probably work in pallago, which has the network. metroid_bread ran out
  of the container's 1.4 GB; given 3 GB it passes every stage. ootbijmqwt still hadn't generated after 15 minutes
  with 3 GB.
- **Windows-made zips:** 4 files store their paths with backslashes (manual_crashteamracingnitrofueled_hallstead,
  pokemon_xy, warioswoods_nes, Wikipelago). Archipelago on Linux doesn't load them either; on Windows Python's
  zip import may, while `community::inspect` refuses them on every system. Not checked: no Windows here.
- **tomba** writes `output/tomba_er_debug.dot` relative to the working folder, which exists in an Archipelago
  checkout but not in pallago's user folder. Counted as class a (it relies on Archipelago's own folder layout).

## What this check can't tell

Anything that needs the real game or a ROM: whether the game's own client or mod connects and items arrive, and
whether the 8 worlds that ask for a ROM or the game's files while generating would generate with them. Generation uses default options
and one player only, so a world that needs other games in the room fails here but may work in a real multiworld. The
serve stage checks the server's side of pallago's handshake, not pallago's Rust decoding of the packets. The
container image is Linux (arm64); pallago's macOS and Windows runtimes could differ for worlds with native code.

## Results

Archipelago 0.6.9, 1088 worlds on the list, checked 2026-12-20T17:26:16Z in 37 minutes. **899 passed every stage.**

### Per stage

| Stage | ok | failed | timed out | not reached |
|---|---|---|---|---|
| download | 1083 | 5 | 0 | 0 |
| install | 1069 | 14 | 0 | 5 |
| load | 988 | 81 | 0 | 19 |
| options | 987 | 1 | 0 | 100 |
| settings | 983 | 4 | 0 | 101 |
| inspect | 983 | 0 | 0 | 105 |
| generate | 899 | 83 | 1 | 105 |
| serve | 899 | 0 | 0 | 189 |
| tracker | 899 | 0 | 0 | 189 |

The tracker stage counts as ok when pallago says why there's no tracker: 899 of them, all `no_adapter` (pallago has adapters only for its own ROM games).

### Per class

| Class | Why | Worlds |
|---|---|---|
| a | its own logic fails with default options | 47 |
| a | not a game: no world in the file | 16 |
| a | its own data or default options are invalid | 13 |
| a | needs a ROM or the game's own files | 8 |
| a | not a game: a tool or client for Archipelago | 7 |
| a | can't generate alone (needs other games in the room, or another generator) | 6 |
| a | not an Archipelago world file | 5 |
| a | needs the network (none in the sandbox; pallago has it) | 4 |
| a | needs a Python package Archipelago doesn't ship | 3 |
| a | the file was changed after the list recorded it | 2 |
| a | parts of its own code are missing | 2 |
| a | expects to run from Archipelago's own folder layout | 2 |
| a | needs more memory than the sandbox's limit | 1 |
| a | timed out | 1 |
| a | the download failed | 1 |
| b | written for another Archipelago version | 21 |
| c | listed, but pallago's Archipelago already includes the game | 31 |
| c | pallago refuses a package name Archipelago loads | 9 |
| c | needs a package pallago leaves out of its runtime | 7 |
| c | over pallago's 64 MB limit (by design) | 2 |
| c | writes to Archipelago's data folder, which pallago's user folder lacks | 1 |

### Worlds that don't load at all

Failed at download, install or load, so pallago can't offer them as games.

| Game | id | Version | Stage | Class | Why | Error |
|---|---|---|---|---|---|---|
| A Hat in Time | ahit | 11.post28 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| A Link to the Past | alttp | 5.1.0.post3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes A Link to the Past, so this copy isn't used. |
| APQuest | apquest | 2.0.0 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes APQuest, so this copy isn't used. |
| APWorld Manager | apworld_manager | 0.0.27 | load | a | not a game: a tool or client for Archipelago | APWorld Manager loaded but isn't offered (a hidden world) |
| Aquaria | aquaria | 1.5.2.post6 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Aquaria, so this copy isn't used. |
| Archipelago Visual Tracker | visualtracker | 0.4.1 | load | a | not a game: a tool or client for Archipelago | Archipelago Visual Tracker loaded but isn't offered (a hidden world) |
| batboy | batboy | 0.1.6 | load | b | written for another Archipelago version | ImportError: cannot import name 'RegionType' from 'BaseClasses' (/opt/pallago/Archipelago/BaseClasses.py) |
| Bizhawk client w/ Universal Tracker integration | bizhawk_ut | 1.3.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Brutal Orchestra | brutal_orchestra | 2.2 | load | b | written for another Archipelago version | TypeError: Version.__new__() missing 1 required positional argument: 'build' |
| Celeste (Open World) | celeste_open_world | 1.1.3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Celeste (Open World), so this copy isn't used. |
| Celeste 64 | celeste64 | 1.4.0.post2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Celeste 64, so this copy isn't used. |
| Chibi Robo | chibi_robo | 1.3.3.1 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'dolphin_memory_engine' |
| ChristmasDelivery | christmasdeliveryapworld-main | 1.0.2 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('christmasdeliveryapworld-main' isn't a Python package name) |
| clone_drone_ap | clone_drone_ap | 2.1.2 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| Color Picker | color_picker | 0.0.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| crt_2026_seed_roller | crt_2026_seed_roller | 1.0.3rc0.post0 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| deathlink_text_client | deathlink_text_client | 1.0 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Discord Rich Presence | rich_presence | 3 | download | a | the file was changed after the list recorded it | changed after it was listed; no older version matches |
| Dolphin Switcher | dolphin_switcher | 1.0.0 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Dynamic Pine | dynamicpine | 99.0.3.post2 | load | a | not a game: a tool or client for Archipelago | Dynamic Pine loaded but isn't offered (a hidden world) |
| EarthBound | earthbound | 4.4.0.post2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes EarthBound, so this copy isn't used. |
| Final Fantasy Mystic Quest | ffmq | 1.7b5 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Final Fantasy Mystic Quest, so this copy isn't used. |
| Final Fantasy Tactics Ivalice Island | fftii | 0.4.0 | load | a | needs a Python package Archipelago doesn't ship | ModuleNotFoundError: No module named 'docutils' |
| Gauntlet Legends | gl | 2.1.7.post2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Gauntlet Legends, so this copy isn't used. |
| Generate Until Successful | generate_until_successful | 1.0.3 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| gzDoom | gzdoom | 0.7.1 | load | a | not a game: a tool or client for Archipelago | GZDoom loaded but isn't offered (a hidden world) |
| Hijack - Pilot Generator | hijack_pilot | 0.0.6 | load | a | not a game: a tool or client for Archipelago | Hijack - Pilot Generator loaded but isn't offered (a hidden world) |
| Hollow Knight | hk | 1.1.4 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Hollow Knight, so this copy isn't used. |
| HydraUTBridge | HydraUTBridge | 0.6.4 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Jak and Daxter The Precursor Legacy | jakanddaxter | 0.5.2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| keymasters_keep_manager | keymasters_keep_manager | 1.0.0 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Kingdom Hearts | kh1 | 2.4.3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| Kirby's Dream Land 3 | kdl3 | 3.0.0b1 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Kirby's Dream Land 3, so this copy isn't used. |
| Landstalker - The Treasures of King Nole | landstalker | 1.3.0 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| League of Legends | lol | 0.2.6 | load | a | needs the network (none in the sandbox; pallago has it) | requests.exceptions.ConnectionError: HTTPSConnectionPool(host='ddragon.leagueoflegends.com', port=443): Max retries exceeded with url: /api/ |
| LEGO Star Wars III: The Clone Wars | lsw3 | 1.4.post6 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'dolphin_memory_engine' |
| LET IT DIE | let_it_die | 1.51 | load | b | written for another Archipelago version | AssertionError: Item and Location Options cannot be specified multiple times |
| Lil Gator Game | lil_gator_game | 1.2.1 | load | b | written for another Archipelago version | ImportError: cannot import name 'RuleWorldMixin' from 'rule_builder' (/opt/pallago/Archipelago/rule_builder/__init__.py) |
| Luigi's Mansion | luigismansion | 0.6.4 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'dolphin_memory_engine' |
| Majora's Mask Recompiled | mm-recomp | 0.2.1a0 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('mm-recomp' isn't a Python package name) |
| Manual_CrashTeamRacingNitroFueled_Hallstead | manual_crashteamracingnitrofueled_hallstead | 6.3.2.post2 | install | a | not an Archipelago world file | Couldn't load: not a valid game file (0 top-level folders: ) |
| Manual_DeadByDaylight-Killer-C34_nivomi | manual_deadbydaylight-killer-c34_nivomi | 0.0.5 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('manual_deadbydaylight-killer-c34_nivomi' isn't a Python package name) |
| Manual_DeadByDaylight-Killer-C35_nivomi | manual_deadbydaylight-killer-c35_nivomi | 0.0.6 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('manual_deadbydaylight-killer-c35_nivomi' isn't a Python package name) |
| manual_mhrise_hub_axxroy | manual_mhrise_hub_axxroy | 1.0.0 | load | b | written for another Archipelago version | ImportError: cannot import name 'SpecialRange' from 'Options' (/opt/pallago/Archipelago/Options.py) |
| manual_mp9_squidy | manual_mp9_squidy | 0.1 | load | b | written for another Archipelago version | zipimport.ZipImportError: module load failed: bad magic number in 'worlds.manual_mp9_squidy': b'o\r\r\n' |
| Manual_ResidentEvil5_Garbo | manual_residentevil5_garbo | 5.post2 | load | a | parts of its own code are missing | ImportError: cannot import name 'before_is_event_enabled' from 'worlds.manual_residentevil5_garbo.hooks.Helpers' (/tmp/user/worlds/manual_re |
| Manual_Walkabout_MusicBlox | manual_walkabout_musicblox | 2.3.0 | load | a | expects to run from Archipelago's own folder layout | FileNotFoundError: [Errno 2] No such file or directory: 'Archipelago/worlds/manual_walkabout_musicblox.apworld' |
| Mega Man 3 | mm3 | 0.1.7 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Mega Man 3, so this copy isn't used. |
| meta_deathlink | meta_deathlink | 1.0.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Metroid Prime | metroidprime | 0.5.4.post2 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'dolphin_memory_engine' |
| Muse Dash | musedash | 1.5.39 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Muse Dash, so this copy isn't used. |
| NieR:Automata | nier_automata | 0.6.8 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| Noita-Killsanity | noita-killsanity | 0.9.4 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('noita-killsanity' isn't a Python package name) |
| nothing_archipelago | nothing_archipelago | 0.2.3 | download | c | over pallago's 64 MB limit (by design) | too big (69 MB; the limit is 64 MB) |
| Old Launcher | old_launcher | 1.0.0 | load | a | not a game: a tool or client for Archipelago | Old Launcher loaded but isn't offered (a hidden world) |
| Old School Runescape | osrs | 4 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| Paint | paint | 0.6.2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Paint, so this copy isn't used. |
| Parkitect | parkitect | 1.7.0.post3 | load | a | parts of its own code are missing | ModuleNotFoundError: No module named 'worlds.parkitect.data.scenarios' |
| Persona 5 Royal (luigiarc) | p5r-luigiarc | 0.5.0 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('p5r-luigiarc' isn't a Python package name) |
| Pokemon BW Dexsanitysanity | pokemon_bw_dexsanitysanity | 1.0.0.post2 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Pokemon BW Extra Logic Plugin | pokemon_bw_extra_logic_plugin | 2.0.2 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Pokemon BW Starters Rando Plugin | pokemon_bw_starter_rando | 1.1.0 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Pokemon Emerald | pokemon_emerald | 2.6.0 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Pokemon Emerald, so this copy isn't used. |
| Pokemon Red and Blue | pokemon_rb | 6b6 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Pokemon Red and Blue, so this copy isn't used. |
| Pokemon X and Y | pokemon_xy | 0.0.4 | install | a | not an Archipelago world file | Couldn't load: not a valid game file (0 top-level folders: ) |
| PokePark | pokepark | 1.2.11 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'dolphin_memory_engine' |
| Postal 2 | postal2 | 1.1.3 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| raccoin | raccoin | 1.4.1 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| Risk of Rain 2 | ror2 | 1.5.0 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Risk of Rain 2, so this copy isn't used. |
| Rune Factory 4 | rune4 | 0.3.2 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'pymem' |
| Satisfactory | satisfactory | 2.3.1.post3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Satisfactory, so this copy isn't used. |
| Scooby-Doo! Unmasked | scooby_doo_unmasked | 0.2.1 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| Seedling | seedling | 0.2.3 | install | a | not an Archipelago world file | Couldn't load: not a valid game file (2 top-level folders: docs, test) |
| shapez | shapez | 0.6.3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| Skyward Sword HD | sshd | 0.7.4.post69 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| Slow Release Client | slowrelease | 0.4.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| sni_ut | sni_ut | 1.0.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Sonic Adventure 2 Battle | sa2b | 2.4.6 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Sonic Adventure 2 Battle, so this copy isn't used. |
| Sonic Robo Blast 2 | srb2 | 2.2 | download | a | the download failed | download failed: HTTP 404 |
| Spyro: A Hero's Tail | spyro-aht | 1.0.9.post2 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('spyro-aht' isn't a Python package name) |
| Stardew Valley | stardew_valley | 7.4.28 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Stardew Valley, so this copy isn't used. |
| Super Mario World | smw | 2.2.2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Super Mario World, so this copy isn't used. |
| Super Smash Bros. 64 | smash64 | 0.1.0.post5 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| T.I.T.S. Integrated Text Service | tits | 0.8.1 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| The Henry Stickmin Collection | henry | 3.post2 | download | c | over pallago's 64 MB limit (by design) | too big (115 MB; the limit is 64 MB) |
| The Wind Waker HD | twwhd | 1.1.1b0 | load | c | needs a package pallago leaves out of its runtime | ModuleNotFoundError: No module named 'pymem' |
| The Wind Waker HD | twwhd-apworld-main | 1.0.2b0 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('twwhd-apworld-main' isn't a Python package name) |
| The Witness | witness | 1 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |
| Total War Warhammer 3 | tww3 | 0.11.8 | load | a | needs a Python package Archipelago doesn't ship | ModuleNotFoundError: No module named 'pygments' |
| TUNIC | tunic | 5.0.2 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes TUNIC, so this copy isn't used. |
| Universal Tracker | tracker | 0.3.9 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Universal Tracker, so this copy isn't used. |
| Universal Tracker Addons | tracker_addons | 0.1.4 | load | a | not a game: no world in the file | Archipelago didn't load this file. |
| Untitled Goose Game | untitled_goose_game | 2.2 | load | b | written for another Archipelago version | AssertionError: Choice option 'random' cannot be manually assigned. |
| UZDoom | uzdoom | 0.9.3 | load | a | not a game: a tool or client for Archipelago | UZDoom loaded but isn't offered (a hidden world) |
| vardrain-- | vardrain | 0.0.0.post4 | install | c | pallago refuses a package name Archipelago loads | Couldn't load: not a valid game file ('vardrain--' isn't a Python package name) |
| Wario's Woods | warioswoods_nes | 1.0.0 | install | a | not an Archipelago world file | Couldn't load: not a valid game file (0 top-level folders: ) |
| Wikipelago | Wikipelago | 2 | install | a | not an Archipelago world file | Couldn't load: not a valid game file (0 top-level folders: ) |
| witchspringr | witchspringr | 0.3.7 | download | a | the file was changed after the list recorded it | changed after it was listed; no older version matches |
| Yacht Dice | yachtdice | 2.3.3 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago already includes Yacht Dice, so this copy isn't used. |
| Yu-Gi-Oh! 2006 | yugioh06 | 2006.post7 | load | c | listed, but pallago's Archipelago already includes the game | Archipelago didn't load this file. |

### Worlds that load but don't generate or serve

| Game | id | Stage | Class | Why | Error |
|---|---|---|---|---|---|
| AP Tombola | aptombola | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Ambo Scored is already placed at EVENT: Card 1 - Ambo Scored |
| APBingo | APBingo | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 25 items. Remaining locations are invalid. |
| APBingo | bingo | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 25 items. Remaining locations are invalid. |
| Beat Saber | beat_saber | generate | a | needs the network (none in the sandbox; pallago has it) | Couldn't create the game: HTTPSConnectionPool(host='api.beatleader.com', port=443): Max retries exceeded with url: /maps?page=0&count=100&ty |
| Beatblockapelago | beatblock | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 40 items. Remaining locations are invalid. |
| Blue Sphere | bluesphere | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: Exception: Blue Sphere is a hint game and cannot be used to generate worlds. Instead, connect to any existing slot |
| Bomberman The Second Attack | bomberman_tsa | settings | a | its own data or default options are invalid | Archipelago rejected these settings: Error generating option chara_model in Bomberman The Second Attack 'Could not find option "17e.bin" for |
| Castlevania: Lords of Shadow | los | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Castle Sewers - Level Complete, Castle Sewe |
| Caves of Qud | cavesofqud | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Level 20.0, Level 20.1, Level 20.2, Level 2 |
| Chrono Trigger Jets of Time | ctjot | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: CTJoT YAML files must be generated from https://www.multiworld.ctjot.com |
| Codeforces | codeforces | generate | a | needs the network (none in the sandbox; pallago has it) | Couldn't create the game: worlds.codeforces.api.UnknownError |
| Crash Bandicoot 3: Warped | crash3 | generate | a | its own logic fails with default options | Couldn't create the game: Tiny Tiger Defeated already exists in the location cache. |
| Crossword | crossword | generate | a | needs a ROM or the game's own files | Couldn't create the game: Exception: must provide puz file path |
| Dragon Ball Z Budokai Tenkaichi 2 | budokai_tenkaichi2 | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Discover: Evil Dragon, Discover: Negative E |
| Final Fantasy V Career Day | ffvcd | generate | a | needs a ROM or the game's own files | To shuffle Final Fantasy V Career Day, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Final Fantasy XIV | ffxiv | generate | c | writes to Archipelago's data folder, which pallago's user folder lacks | Couldn't create the game: [Errno 2] No such file or directory: '/tmp/user/data/ffxiv_rule_data.json |
| Five Nights at Frickbear's 3 | frickbears3 | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 6 items. Remaining locations are invalid. |
| Five Nights at Fuckboy's | fnafb1 | generate | a | its own logic fails with default options | Couldn't create the game: Backroom - Alpha Party Hat already exists in the location cache. |
| Geometry Dash | geometrydash | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Stereo Madness, Base After Base, Jumper, St |
| Guitar Hero II | gh2 | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Free Bird - 3 Stars, Stonehenge - All Songs |
| Hangman | hangman | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 1 items. Remaining locations are invalid. |
| Horse Riding Classic | horse_riding_classic | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 55 items. Remaining locations are invalid. |
| Into the Breach | into_the_breach | generate | a | needs a Python package Archipelago doesn't ship | Couldn't create the game: No module named 'pysat |
| Jurassic Park | jurassic_park | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Robert Muldoon ID Card, Ray Arnold ID Card] |
| Kerbal Space Program 1 | ksp1 | generate | a | its own logic fails with default options | Couldn't create the game: KSP1 'Player1': the post-fill physics cross-check could not verify this seed is completable — a cheap-rule vs capa |
| Logic Test | logic_test | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: Exception: Logic Test requires at least one other player (a world under test). |
| Manual_CastleMinerZ_Garbo | manual_castleminerz_garbo | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Mine Iron Ore, Mine Gold Ore, Mine Diamonds |
| Manual_CrashTeamRacing_Hallstead | manual_crashteamracing_hallstead | options | a | its own data or default options are invalid | TypeError: argument of type 'int' is not iterable |
| Manual_ESCHATOS_Flit | manual_eschatos_flit | generate | a | its own data or default options are invalid | Couldn't create the game: Exception: |
| Manual_HalfLife2_RelentingZero | manual_halflife2_relentingzero | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Progressive Chapter Cleared is already placed at (RLD) Escaped Train Yard Ambush |
| Manual_HalfLife2Episode1_RelentingZero | manual_halflife2episode1_relentingzero | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Progressive Chapter Cleared is already placed at (DI) Escaped The Citadel |
| Manual_HalfLife2Episode2_RelentingZero | manual_halflife2episode2_relentingzero | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Progressive Chapter Cleared is already placed at (TTWF) Enter This Vortal Coil |
| Manual_KirbyForgottenLand_TailsMK4 | manual_kirbyforgottenland_tailsmk4 | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Progressive Stage Clear is already placed at DG - Stage Clear |
| Manual_MarioKart7_BigBradley | manual_mariokart7_bigbradley | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Time Trial Trophy is already placed at Flower Cup Staff Ghosts Defeated Trophy |
| Manual_MarioKart7Local_BigBradley | manual_mariokart7local_bigbradley | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Grand Prix Trophy is already placed at Mushroom Cup 1st Place, 50 CC |
| Manual_mp9v1_squidy | manual_mp9v1_squidy | generate | a | its own logic fails with default options | Couldn't create the game: Magma Mine - miniboss already exists in the location cache. |
| Manual_mp9v2_squidy | manual_mp9v2_squidy | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [use every dice block type] |
| Manual_mp9v3_squidy | manual_mp9v3_squidy | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [use every dice block type] |
| Manual_OutcomeMemories_1sobbe | manual_outcomememories_1sobbe | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 2 items. Remaining locations are invalid. |
| Manual_Pikmin3_squidy | manual_pikmin3_squidy | generate | a | its own logic fails with default options | Couldn't create the game: Garden of Hope - Astringent Clump already exists in the location cache. |
| Manual_PlateUp_Nicopopxd | manual_plateup_nicopopxd | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Victory Token is already placed at Steak - Beat Day 15 {Token} |
| Manual_RiftoftheNecrodancer_Axxroy | manual_riftofthenecrodancer_axxroy | generate | b | written for another Archipelago version | Couldn't create the game: Exception: Use adjust_filler_items instead. |
| Manual_SlimeRancher_Axxroy | manual_slimerancher_axxroy | generate | a | its own logic fails with default options | Couldn't create the game: At the start of distribute_items_restrictive, there are items in the multiworld itempool that are already placed o |
| Manual_SMO_mp3 | manual_smo_mp3 | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Sand: Sand Kingdom Timer Challenge 3, Lake: |
| Manual_Sprashfecta_MuffinJets | Manual_Sprashfecta_MuffinJets | generate | b | written for another Archipelago version | Couldn't create the game: MultiWorld' object has no attribute 'Crash_1 |
| Manual_TaleofTwoWastelands_FallenKingdoms | manual_taleoftwowastelands_fallenkingdoms | generate | a | its own logic fails with default options | Couldn't create the game: At the start of distribute_items_restrictive, there are items in the multiworld itempool that are already placed o |
| Manual_TaylorSwiftDiscography_bennydreamly | manual_taylorswiftdiscography_bennydreamly | generate | a | its own logic fails with default options | Couldn't create the game: No more spots to place 1 items. Remaining locations are invalid. |
| Manual_TheHenryStickminCollection_Coolpro | manual_thehenrystickmincollection_coolpro | generate | a | its own logic fails with default options | Couldn't create the game: At the start of distribute_items_restrictive, there are items in the multiworld itempool that are already placed o |
| Manual_theHunterCotWTrophyHunt_Camoufladies | manual_thehuntercotwtrophyhunt_camoufladies | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Diamond Trophy is already placed at Axis Deer - Diamond (217.2) |
| Manual_TheVault_Chakraa | manual_thevault_chakraa | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: Exception: The Vault (Player1) can't be played alone: its keys have to be hidden in other games. Add at least one  |
| Manual_THMusic_Awesome7285 | manual_thmusic_awesome7285 | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Final Boss Completed is already placed at HRtP: Civilization of Magic |
| Manual_YakuzaDeadSouls_CFood | manual_yakuzadeadsouls_cfood | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Substory Token is already placed at Big Daddy Part 2 - Token |
| Mario is Missing | mariomissing | generate | a | needs a ROM or the game's own files | To shuffle Mario is Missing, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Mario Kart 64 | mk64 | generate | a | needs a ROM or the game's own files | To shuffle Mario Kart 64, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Mario Party Advance | mpadv | generate | a | needs a ROM or the game's own files | Couldn't create the game: [Errno 2] No such file or directory: 'Mario Party Advance (USA).gba |
| Mental Omega | mental_omega | settings | a | its own data or default options are invalid | Archipelago rejected these settings: Error generating option mission_goal in Mental Omega 15 is higher than maximum 0 for option MissionGoal |
| Metroid Bread | metroid_bread | generate | a | needs more memory than the sandbox's limit | container ended (exit 137):   warnings.warn(f"Could not find {filenames[1]} to load options. Creating a new one.") |
| Modded Minecraft | moddedminecraft | generate | a | its own data or default options are invalid | Couldn't create the game: The final goal (adv minecraft:end/kill_dragon (Free the End)) does not appear to be in the check data |
| Momodora 4 - Reverie Under the Moonlight | momo4 | generate | a | its own data or default options are invalid | Couldn't create the game: Duplicate item reference of "Bellflower" in "Momodora 4 - Reverie Under the Moonlight" of player "Player1". Please |
| Monster Hunter Frontier | monsterhunterfrontier | generate | b | written for another Archipelago version | Couldn't create the game: MultiWorld' object has no attribute 'per_slot_randoms |
| Nicktoons: Battle for Volcano Island | nicktoons_bfvi | generate | a | its own data or default options are invalid | AttributeError: module 'worlds.nicktoons_bfvi.world' has no attribute 'type[NicktoonsBFVISettings]'. Did you mean: 'NicktoonsBFVISettings'? |
| Ocarina of Time but it's just Master Quest Water Temple | ootbijmqwt | generate | a | timed out | container ended (exit 137):   warnings.warn(f"Could not find {filenames[1]} to load options. Creating a new one.") |
| One Step From Eden | osfe | generate | a | its own data or default options are invalid | Couldn't create the game: YAML config generates more items (235) than locations (174). Either enable more characters or generate fewer items |
| Phantom Blade Zero | phantom_blade_zero | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Mountain of Imprisonment - Defeat Huangxing |
| Pharcryption | pharcryption | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: There must be at least one additional non-Pharcryption or non-Archipelago world. |
| Resident Evil 3 Remake | residentevil3remake | generate | a | its own logic fails with default options | Couldn't create the game: Operations Room (JA) -> Operations Room 2 (JA) already exists in the entrance cache. |
| Resident Evil 7 | residentevil7biohazard | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Captain's Cabin - In the upper side of the  |
| Rogue Legacy | rogue_legacy | generate | b | written for another Archipelago version | Couldn't create the game: MultiWorld' object has no attribute 'architect |
| Santa | santa | generate | a | its own data or default options are invalid | Couldn't create the game: PerGameCommonOptions' object has no attribute 'locations |
| SBURBelago | sburbelago | generate | a | can't generate alone (needs other games in the room, or another generator) | Couldn't create the game: SBURBelago is a meta-world and requires other worlds to generate. |
| Shining in the Darkness | shining_itd | generate | a | needs a ROM or the game's own files | To shuffle Shining in the Darkness, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Slay The Princess | slay_the_princess | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Take the Blade in The Grey] |
| SlotLock | slotlock | generate | a | its own logic fails with default options | Couldn't create the game: [Player1] No sphere 1 remaining in the multiworld. To fix this, either: |
| SM64 Romhack | sm64hacks | generate | a | needs the network (none in the sandbox; pallago has it) | Couldn't create the game: HTTPSConnectionPool(host='api.github.com', port=443): Max retries exceeded with url: /repos/DNVIC/sm64hack-archipe |
| Sonic 3 & Knuckles | s3k | generate | a | its own data or default options are invalid | Couldn't create the game: No goal is selected. Please set at least one of: big_rings_goal, chaos_emeralds_goal, or super_emeralds_goal |
| Sonic Frontiers | SonicFrontiers | generate | b | written for another Archipelago version | Couldn't create the game: compared against an int that could never be equal. Goal(Defeat Giganto) == 1 |
| Sonic Frontiers | sonic_frontiers | generate | b | written for another Archipelago version | Couldn't create the game: compared against an int that could never be equal. Goal(Defeat Giganto) == 2 |
| Status Lock | status_lock | settings | a | its own data or default options are invalid | Archipelago rejected these settings: Error generating option goal_choice in Status Lock 'Could not find option "goaltype.giant_crystal" for  |
| Streets of Rage | streets_of_rage | generate | a | its own logic fails with default options | Couldn't create the game: Exception: Item Stage Clear is already placed at Aboard The Ferry - Aboard The Ferry Boss Beaten |
| Super Mario RPG Legend of the Seven Stars | smrpg | generate | b | written for another Archipelago version | Couldn't create the game: Exception: Utils.get_options() is deprecated. Use the settings API instead. |
| Taskipelago | taskipelago | generate | a | its own data or default options are invalid | Couldn't create the game: Exception: Taskipelago: tasks list is empty. |
| Tomba! | tomba | generate | a | expects to run from Archipelago's own folder layout | Couldn't create the game: [Errno 2] No such file or directory: 'output/tomba_er_debug.dot |
| Ufouria | ufouria | generate | a | needs a ROM or the game's own files | To shuffle Ufouria, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Wario Land | wl | generate | a | needs a ROM or the game's own files | To shuffle Wario Land, pallago needs its ROM on this computer. Add the folder with the ROM, then try again. |
| Wario Land 3 | wl3 | generate | a | its own logic fails with default options | Couldn't create the game: Could not access required locations for accessibility check. Missing: [Above the Clouds - Blue Chest] |
| YARGGuitarHeroWarriorsOfRock | YARGGuitarHeroWarriorsOfRock | settings | a | its own data or default options are invalid | Found unexpected key Guitar Hero Warriors Of Rock in Enabled Setlists. Allowed keys: frozenset({'Guitar Hero Warriors of Rock'}). Found unex |
| Ys Felghana | Ys_Felghana | generate | a | its own logic fails with default options | Couldn't create the game: Mountain - Defeat Ligaty already exists in the location cache. |
| Ys Felghana | ys_felghana | generate | a | its own logic fails with default options | Couldn't create the game: Mountain - Defeat Ligaty already exists in the location cache. |
| Zelda's Adventure GDX | zagdx | generate | a | its own logic fails with default options | Couldn't create the game: Shrine of Earth Enemy in S107 #0 slain |

### Files changed after the list recorded them

7 worlds' newest file no longer matches the list's size and SHA-256. pallago tries up to 3 older versions, as `community::download` does.

- APBingo 1.2.3.post2: installed 1.2.3 instead
- rich_presence 3: no older version matches
- dkc 1.2.3: installed 1.2.2 instead
- gta_vice_city 2.1.2: installed 2.1.1 instead
- pokemon_stadium 1.2.0: installed 1.1.0 instead
- witchspringr 0.3.7: no older version matches
- yakuza_gaiden 0.9.0: installed 0.8.0 instead

### Imports of packages proposed for removal from the runtime

Read from the files with `ast`, not run. "load": at module level of the package or a module it imports on load; "elsewhere": inside functions or client modules only.

| Package | Where | Worlds |
|---|---|---|
| aiohttp | elsewhere | 4: forager, nuclear_throne, osu, x2wotc |
| attr | elsewhere | 2: chants_of_sennaar, msr |
| attr | load | 4: apgo, hitman_woa, portal2, yayarg |
| attrs | elsewhere | 1: msr |
| factorio_rcon | elsewhere | 5: factorio_bobs, factorio_modpacks, factorio_platformer, factorio_saws, factorio_space_age |
| google.protobuf | load | 1: dk64 |
| loguru | elsewhere | 1: banjo_tooie |
| psutil | elsewhere | 15: LostKingdoms2, burger_shop, burger_shop_2, dynamicpine, gatoroboto, jak3, jakii, kh3, luigismansion, mario_sports_mix, nsmbw, smgalaxy, sms, sshd, tony_hawks_pro_skater_1_2 |
| psutil | load | 2: lsw3, rune4 |
