# PC game setup recipes, starting with Stardew Valley: design

Date: 2026-12-14. Status: approved 2026-12-14.

## Intent

Emulated games are easy for Pallago: patch a ROM, start an emulator. PC games each have their own
setup: a mod loader, a mod whose version must match the room, a special way to launch. Players do
this by hand from a guide. Pallago should do it for them, one game at a time, from a **library of
recipes we maintain**: one small data file per game that says how to set that game up.

The first recipe is **Stardew Valley** (official Archipelago game, very popular, runs on macOS,
Windows and Linux, installed on the owner's Mac for a real test). Elden Ring is the intended
second recipe, so the format must not be shaped around Stardew alone.

## Goals

1. A recipe format (data, not code) and an engine in `pallago-core` that carries a recipe out.
2. A Stardew Valley recipe: find the game, install SMAPI (its mod loader) into the game folder,
   fetch the StardewArchipelago mod that matches Pallago's bundled Archipelago, start the game
   through SMAPI, and give the player the room details to enter.
3. Every file Pallago adds or replaces in a game folder is recorded, and a **Remove** action puts
   the folder back exactly.
4. The game appears in the Library with a set-up checklist and a Play button, like Pokémon Emerald.

## Non-goals

- Recipes downloaded or updated outside an app release, and recipes written by the community
  loaded at run time. Recipes ship inside the app. (The format is designed so this could come.)
- Elden Ring, or any second game.
- Optional "supported mods" for Stardew, or loading the player's own mods in an Archipelago run.
- Finding games from stores other than Steam. Other installs use "Choose folder".
- Buying, downloading or updating the game itself.

## Anti-goals

- A recipe must not be able to do anything outside its two folders or fetch unchecked files. A
  recipe can run only a program from its own checksum-pinned downloads, with fixed arguments,
  shown to the player first. If reviewing a recipe needs more than reading it, the format has
  failed.
- Pallago must never leave a game folder in a state it cannot undo, and must never delete or
  overwrite a file it did not put there without keeping a backup.
- Nothing is written to a game folder before the player has seen what will be added and agreed.

## Approaches considered

- **A. Build Stardew directly, extract a format with game two.** Least rework risk. Not chosen.
- **B. Recipe format now, Stardew as the first recipe (chosen by the user).** A real library from
  the start; accepted risk: the format may need changes for Elden Ring.
- **C. A Python script per game shipped in the app.** Most flexible, but a script can do anything,
  so community recipes could never be accepted without full review. Rejected.

## The recipe format

One JSON file per game in `recipes/` at the repository root, bundled with the app (JSON because
the app already reads it; no new dependency). Validated when loaded; a recipe that fails
validation is not offered, and the failure is a test failure in CI for bundled recipes.

```json
{
  "format": 1,
  "id": "stardew-valley",
  "game": "Stardew Valley",
  "world": "7.*",
  "find": {
    "steam_app": 413150,
    "marker": { "macos": "Contents/MacOS/Stardew Valley.dll", "windows": "Stardew Valley.dll", "linux": "Stardew Valley.dll" }
  },
  "loader": { "version_file": { "macos": "game:Contents/MacOS/StardewModdingAPI.dll", "windows": "game:StardewModdingAPI.dll", "linux": "game:StardewModdingAPI.dll" }, "minimum": "3.0.0" },
  "downloads": {
    "smapi": { "url": "https://github.com/Pathoschild/SMAPI/releases/download/4.5.2/SMAPI-4.5.2-installer.zip", "size": 41889142, "sha256": "dd01ddca…" },
    "mod":   { "url": "https://github.com/agilbert1412/StardewArchipelago/releases/download/7.4.28/StardewArchipelago.7.4.28.zip", "size": 24336838, "sha256": "93eec68e…" }
  },
  "steps": [
    { "do": "unpack", "part": "loader", "from": "smapi", "into": "data:smapi" },
    { "do": "run", "part": "loader", "program": { "macos": "data:smapi/SMAPI 4.5.2 installer/internal/macOS/SMAPI.Installer", "…": "…" },
      "args": { "macos": ["--install", "--game-path", "{game}/Contents/MacOS", "--no-prompt"], "…": "…" } },
    { "do": "unpack", "part": "mod", "from": "mod", "into": { "macos": "game:Contents/MacOS/Mods", "windows": "game:Mods", "linux": "game:Mods" } }
  ],
  "undo_run": { "program": "…the same installer…", "args": ["--uninstall", "--game-path", "{game}", "--no-prompt"] },
  "protect": { "macos": ["Contents/MacOS/StardewValley", "Contents/MacOS/steam_appid.txt"], "…": "…" },
  "launch": { "program": { "macos": "game:Contents/MacOS/StardewModdingAPI", "windows": "game:StardewModdingAPI.exe", "linux": "game:StardewModdingAPI" }, "args": [] },
  "connect": { "how": "manual", "note": "Create a new farm, then enter these on the character screen." }
}
```

(Shortened with `…`; the full file is `recipes/stardew-valley.json`.)

Meaning:

- `game` is Archipelago's exact game name. `world` is which versions of that game's bundled
  Archipelago world the recipe works with (the `world_version` in the world's `archipelago.json`,
  7.4.25 for Stardew today; the mod's releases follow the same numbering). The helper's catalog
  must report each game's world version; that is a small helper change in scope here. Outside the
  range the Library says the recipe does not match this Pallago.
- `find` locates the game: by Steam app id (reading Steam's library list on each OS), confirmed by
  a `marker` file that must exist. "Choose folder" is always offered and uses the same marker.
- `downloads` are fetched over HTTPS only from an allow-list of hosts (the same GitHub release
  hosts community games already use), with a size cap of 256 MiB for recipes (community games
  keep their 64 MiB), and must match `size` and `sha256`. Share the download-and-check code with
  community games rather than copying it. Pinned
  versions change only when the recipe changes.
- Paths have one of two roots: `game:` (the located game folder) or `data:` (Pallago's own folder
  for this recipe, `<app data>/recipes/<id>/`). Relative only; no `..`, no absolute paths, no
  symlinks followed or created; archive entries are checked the same way.
- Steps, a closed set for format 1: `unpack`, `copy`, `write`, `run`. Each may say which `part`
  it belongs to (`loader` or `mod`) and limit itself to some OSes with `only`.
  - `unpack`: extract a downloaded zip, or one zip nested inside it (`inner`), into a root.
    Unix executable bits in the archive are kept.
  - `copy`: copy a file within or between the two roots.
  - `write`: write a small text file from a template with `{address}`, `{slot}`, `{password}`,
    `{data}`, `{game}`. (Not used by Stardew; here so a game that reads its room from a file
    needs no format change.)
  - `run`: start a program that an earlier `unpack` of the same recipe put under `data:`, so it
    comes from a checksum-pinned download; validation rejects any other program. Its arguments
    are fixed by the recipe, with only `{game}` and `{data}` filled in. No shell, no environment
    from the recipe, a timeout (300 s unless the recipe sets one, at most 1800 s), and the exit
    code is checked. Its output goes to a log in Pallago's logs folder. The program's SHA-256 is
    checked again just before it starts.
  - A top-level `undo_run` (same rules) is what Remove runs to undo the recipe's runs.
  - A top-level `protect` lists, per OS, the game-folder files (relative paths, same rules as
    every other path) that the official installer or uninstaller is known to replace or delete.
    The list comes from a real before-and-after checksum run of the installer, never from
    reading its source alone.
  - A top-level `owns` (decided 2026-12-14, after the first real run) has `folders`, per OS, the
    game-folder folders (relative paths, same rules as `protect`) that the loader and the game
    fill with files setup is known to cause: the loader's bundled mods, the mod's own folder, the
    game's backup copies of saves. Its `note` says in plain words what they hold, for Remove's
    confirmation. Like `protect`, the list comes from a real run.
  Per-OS values are objects keyed `macos`, `windows`, `linux`; a missing key means the recipe does
  not support that OS.
- `loader` names the mod loader's version file and the minimum version the mod needs, so a loader
  the player installed themselves can be checked.
- `launch` starts one program from one of the two roots, with templated arguments.
- `connect.how`: `manual` (Pallago shows address, slot name and password with copy buttons and the
  recipe's note), `file` (a `write` step carried them) or `args` (they are in `launch.args`).

## The record and undo

- Before the first write into a game folder, Pallago shows the list of files it will add and
  replace, and where, and each program it will run: its name, the release it comes from and its
  arguments, with a note that the program will change the game folder and that Pallago checks
  the folder afterwards. Declining changes nothing.
- A journal at `data:journal.json` records, for the game folder: each file added (with its
  SHA-256 as written), each file replaced (with the original's SHA-256 and a backup copy under
  `data:backup/`), and each folder created. It is written before the files it describes, so a
  crash mid-install is still undoable.
- **Remove** deletes added files whose content still matches what Pallago wrote, restores
  backups, removes folders it created if empty, then deletes the recipe's data folder. A file the
  player or a game update changed since is left in place and named to the player.
- **A mod loader the player installed themselves is left alone.** If the files a step would add
  are already there and Pallago has no journal for them, setup writes nothing to the game folder
  for that step, says it is using the existing install, and Remove will not touch it. Pallago
  only ever removes what its own journal lists.
- Setting up again over an existing journal first removes, then installs (this is how a recipe's
  new mod loader version is applied).
- Files under `data:` need no journal; the folder is Pallago's.
- A `run` step's own changes cannot be journaled file by file. Before the first run, Pallago
  fingerprints the game folder (every relative path with its size and SHA-256; no copies), and
  the journal records that a run happened. Remove undoes Pallago's own journal first, then runs
  `undo_run`, then fingerprints the folder again and names every path that differs: left over,
  missing or changed since setup. A setup that fails is removed the same way, and the error says
  whether the folder is back as it was.
- A fingerprint has checksums but no content, so it can name a file the installer replaced or
  deleted but not put it back. For the recipe's `protect` files, Pallago copies each one that
  exists into `data:backup/` just before the first run and records its checksum, or that it
  didn't exist, in the journal. After `undo_run`, and equally after a failed setup, each is put
  back exactly: restored when missing or different, deleted when it didn't exist before. The
  fingerprint comparison stays as the safety net for anything not listed.
- Before that comparison, Remove deletes every path the fingerprint from before setup doesn't
  have (in any letter case) that is inside an `owns` folder: never through a link (a link stays
  and is asked about), and never a path that was there before setup. Then each owned folder,
  and each folder above it such as `Mods`, goes when it is empty and wasn't there before setup.
  Remove's confirmation lists the owned folders and the recipe's note before anything goes.
  This happens only when the walk that made the fingerprint read every folder and entry
  (recorded beside it as `data:fingerprint-complete.json`); a walk that couldn't read something,
  or a record from an earlier pallago, sends everything new to the question below.
  Everything else new still waits for the player, below: pallago never deletes a mod or file it
  can't attribute to its setup without asking. (On the first real run Remove left 11 such
  paths, all in what are now Stardew's owned folders, and the folder was byte-identical only
  after a second prompt.)
- When the comparison finds paths that weren't there before setup, Remove keeps the fingerprint
  and that list as `data:leftovers.json` (everything else in the data folder goes), so the offer
  survives an app restart. The result lists them and offers **Delete these too**, behind a
  confirmation that shows the list. It deletes only listed paths the fingerprint doesn't have
  (in any letter case, since macOS disks usually ignore case), never through a link and never
  outside the game folder, then the folders left empty; anything added since stays. It compares
  again and says "The game folder matches how it was before setup" only when that is true, then
  drops the record. **Keep them**, or setting up again, drops the record and changes nothing.

## What Play does for a recipe game

- **Ready** means: the game folder passes the marker check, every file in the journal is present
  (checked each time the checklist opens, so a Steam update or "verify files" that removed the
  mod loader shows as "needs setting up again", with the same Install action), the mod's files
  are in place, and Pallago knows the room address and slot name.
- **Play** starts the recipe's `launch` program as a plain child process, then joins Pallago's
  tracker to the same slot with the details Pallago holds. The tracker does not depend on what
  the player types in the game. There is no bridge and no "stop": Pallago does not close the
  game. When the process ends, the checklist offers Play again.
- This is a small supervisor of its own, not an extension of the emulator one.
- State kept in settings, per recipe: the chosen game folder. It is checked against the marker
  every time. Everything else is derived from the journal and the data folder.

## Stardew Valley specifics

- Pallago's bundled Stardew world is 7.4.25, so the recipe pins the newest 7.x release of
  StardewArchipelago (releases 8.x would not work) and a SMAPI release that mod supports.
- Recipes install exactly as a player following the game's official Archipelago setup guide
  would. For Stardew that is: run SMAPI's own installer, then unzip StardewArchipelago into the
  game's `Mods` folder, then start SMAPI.
- The recipe unpacks the SMAPI installer zip under `data:smapi` and runs this OS's installer
  program directly (not the `.command`, `.bat` or `.sh` wrapper) with
  `--install --game-path <game> --no-prompt` (on macOS the game path is `Contents/MacOS` inside the
  `.app`). Remove runs it with `--uninstall`. The installer can exit 0 without installing, so
  setup also checks that SMAPI's launcher is there afterwards.
- StardewArchipelago is unpacked by Pallago itself into the game's `Mods` folder, journaled file
  by file. Pallago never changes or removes a mod it did not add; a `Mods` folder it created is
  removed only if empty. SMAPI's uninstaller leaves `Mods` (with SMAPI's own ConsoleCommands and
  SaveBackup) in place, and Remove names it as left over.
- If StardewArchipelago is already in `Mods`, Pallago leaves it alone and checks its version from
  its `manifest.json`; a different version is shown, and the player updates it.
- SMAPI is started plainly, with no `--mods-path`.
- An existing SMAPI install is used as it is: Pallago writes nothing for it and never uninstalls
  it. Its version is read from `StardewModdingAPI.dll`; if it is older than the mod needs, the
  checklist says to update it and Play stays off.
- The room details are typed on the new-farm screen. Unless the builder finds a supported way for
  the mod to read them, `connect.how` is `manual`.
- On macOS and Linux SMAPI's installer replaces the game's launcher (`StardewValley`) with its
  own script and keeps the original as `StardewValley-original`, so starting the game through
  Steam starts the modded game until Remove. Remove's uninstaller puts the launcher back. Windows
  has not been measured.

## What the real run settled (2026-12-13, macOS, SMAPI 4.5.2, StardewArchipelago 7.4.28, game 1.6.15)

Checksums of every file in the owner's game folder were taken before setup, after setup and
after Remove.

- Setup, Play and connecting worked. SMAPI starts from inside the `.app` with no extra signature.
- Setup added 310 files and changed two: `Contents/MacOS/StardewValley` (the launcher, replaced
  as above) and `Contents/MacOS/steam_appid.txt` (rewritten from `480` to `413150`).
- After Remove the launcher was back, byte-identical, but `steam_appid.txt` was gone: SMAPI's
  uninstaller deletes it. Both are now in the recipe's `protect` list. Reading SMAPI's source had
  missed the `steam_appid.txt` change.
- Left behind: `Mods/ConsoleCommands/*` and `Mods/SaveBackup/*` (the uninstaller leaves them),
  `Mods/StardewArchipelago/config.json` (written by the mod while running, so not in the journal)
  and `save-backups/<date> - SMAPI 4.5.2 with Stardew Valley 1.6.15.zip` (written by SMAPI's
  SaveBackup at first launch; it holds a copy of the player's saves). The result screen named all
  of them correctly; "Delete these too" now offers to clear them.
- Outside the game folder the game created a new save and `startup_preferences` under
  `~/.config/StardewValley`. Those are the player's, and Pallago never touches them.
- Play stayed off, with no reason given, until the address and slot were typed, although Pallago
  was hosting the room. Play now fills in the room Pallago hosts or has joined
  (`localhost:<port>` when this computer hosts it) and says why when it is off.
- Still unmeasured: Windows and Linux (the Linux `protect` list mirrors macOS's; Windows lists
  none; both `owns` lists are macOS's folders without `Contents/MacOS/`), and whether SMAPI's
  installer on those OSes changes anything else.

## Screens

- **Library:** games with a recipe are listed with the ROM games, under their own heading, each
  with its state: not found, found (Set up), ready (Play), or "recipe doesn't match this version".
- **Set up / Play checklist** (same pattern as Pokémon Emerald's): the game folder (found, or
  Choose folder); the mod loader (Install, after the confirmation listing the files); the
  Archipelago mod (downloaded and checked); the room (taken from the room you joined or opened
  from, else asked). **Play** starts the game, shows the room details with copy buttons and the
  recipe's note, and joins Pallago's tracker to the same slot.
- The room details and **Play** show only while pallago is in a game of this title (decided
  2026-12-14: a pre-filled `localhost:38281` and a Play that started the game with no game to
  join misled the owner twice). Otherwise the screen is the setup part and **Play by myself**,
  which starts a game; that start sets the game up if it needs to.
- **Remove setup** on the checklist, with a confirmation, then the result (what was restored,
  what was left and why).
- **Progress** (decided 2026-12-14): while setting up or removing, the screen shows the stage
  running and a bar. The core sends each stage as an event (`Event::RecipeProgress`, and the
  view's `progress`): downloads count bytes as they arrive, copying and removing count files,
  and a stage that can't be measured (an installer program running, the folder being checked)
  has `total` 0 and shows an unmeasured bar with its name. The start's set-up step can use the
  same event.

## Constraints

- `AGENTS.md` rules: core stays UI-free and tested; tests write only to temp dirs (a fake game
  folder), bind 127.0.0.1, and never touch a real game install; fmt, clippy and `mise run test`
  stay clean; screenshots for every new state.
- Downloads reuse the community-games download checks (hosts, size cap, SHA-256). No new crates
  unless unavoidable; keep `Cargo.lock` changes to what a new crate needs.
- A real run against the owner's Stardew Valley is a separate, later step that only the owner
  approves at the time: checksums of the whole game folder before, the run, Remove, and checksums
  after must be identical. A worker never touches the real game folder on its own.

## Decided by the user

- Stardew Valley first; Elden Ring later (the user has a Windows PC with it for testing).
- Recipes are data files in a format designed now (approach B).
- Pallago may write into the game folder, after asking, with a record and an exact undo.
- Recipes install exactly as a player following the official guide would.
- Stardew runs SMAPI's own installer.
- The owner's installed Stardew Valley may be used for a real test, restored afterwards.

## Calls made while writing (not yet confirmed by the user)

- JSON, in `recipes/` at the repository root, bundled in the app; no remote updates.
- The closed step set (`unpack`, `copy`, `write`, `run`) and a single `launch`.
- Steam is the only store searched; everything else uses Choose folder.
- PC games are listed in the existing Library screen rather than a new screen.
- Pallago's tracker joins the same slot as the game when Play is pressed.
- An existing SMAPI install is reused and never removed; drift is checked when the checklist
  opens; recipe downloads are capped at 256 MiB; the helper reports world versions.

## Left to the builder

- The exact SMAPI and mod versions, URLs, sizes and checksums, and the per-OS paths inside the
  game folder; found by reading SMAPI's installer and testing against a fake folder, then
  confirmed in the owner-approved real run (see "What the real run settled").
- How Steam's library list is read on each OS, and the types and module layout of the engine.
- Whether the mod can take the room details without typing.
- How the app bundles `recipes/`, and how the checklist reuses the existing Play checklist code.

## Checking it

- Core tests against fake game folders in temp dirs: validation (bad paths, `..`, unknown step,
  wrong host, missing OS), each step, zip entries that try to escape, checksum and size
  mismatches, the journal written before files, undo restoring byte-identical content, undo
  after a simulated crash mid-install, undo leaving changed files alone, set up twice.
- A test that every bundled recipe validates.
- Component and Playwright tests and screenshots for each Library and checklist state.
- By hand, with the owner's approval: the real Stardew Valley run described under Constraints, on
  macOS. Windows and Linux are covered by tests only until someone runs them for real.
