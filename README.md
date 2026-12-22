<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/horizontal-light.png">
    <img src="assets/logo/horizontal.png" alt="pallago" width="360">
  </picture>
</h1>

A client and tracker for [Archipelago](https://archipelago.gg) multiworld randomizers, for macOS,
Windows and Linux.

Archipelago ships no macOS build, and many of its games need BizHawk, which doesn't run on a Mac.
pallago aims to be one download: join a room, see what you've checked and what you can reach
next, then patch your ROM and start the emulator, without installing Python or building anything.

## Status

Early, and not released yet.

**Works today**

- **Your runs and games**, the first screen, with two pages at the top. **Runs** lists every run you started: continue it, see who is in it, rename it, copy its invite link or delete it; pallago opens here once you have one. **Games** is every game pallago can play, as a cover grid by console. Choose a game to play it by yourself or with friends; **I was invited** takes a link or file from a friend. Drop a patch file on it to play that. The screens for people who know Archipelago (player file, hosting, joining by address, community games, stream overlay) are under **Advanced**. Recent rooms come back with Resume under Advanced.
- **Join:** paste an archipelago.gg room link or an address, then pick your name from the room's
  players.
- **Make my player file** for any game the bundled Archipelago ships, including list, set and dict
  options such as starting items and excluded locations.
- **Host a game** on archipelago.gg, with a share link, or on this computer: same Wi-Fi or a
  forwarded port 38281, with an optional password. A game hosted here stops when pallago quits.
- **Play a Pokémon Emerald patch.** A checklist covers RetroArch, its mGBA core, your ROM (plain or
  zipped, checked once and remembered) and the room address when the patch lacks one, with an
  optional room password. Play then patches the game, opens RetroArch, links it through the bridge
  and joins the tracker. Verified end to end on macOS with a real game: items sent from the room
  arrive in game, and checks made in game show on the tracker. Closing RetroArch stops the link and
  brings Play back with Play again.
- **Library:** every game Archipelago patches a ROM for, with whether your ROM is found and whether
  Play supports it. Add ROM folders and pallago finds the right base ROMs in them by checksum, also
  inside zips, with a SNES or iNES header, or in another N64 byte order, so Play's ROM step fills in
  by itself. It only reads the folders; a ROM that needed unzipping or fixing is copied into
  pallago's own data folder. A ready game offers Play by myself and Play with friends; under Other ways to play, it reopens the last patch for the game, or asks for one.
- **Community games:** from Advanced, install `.apworld` games other players made, from the
  community list (github.com/silasary/apworlds, with search, an 18+ filter and updates) or from a file
  you open or drop. Every install asks first, because a community game is Python code that runs on
  this computer. Downloads come only from GitHub releases and must match the list's size and SHA-256.
  The player file, the Library and hosting see a new game at once. A game that fails to load shows
  Archipelago's error and leaves the others working.
- **Tracker:** checks by region, Available / All / Done filters, an Activity list, light and dark
  appearance, reconnect with back-off. The window title shows the room.
- **Items, Hints and Chat** beside the tracker: received items with counts and senders, hints for
  your items and the ones you hold for others (kept current as the room changes them), and the
  room's messages with a field to chat or ask for a `!hint`.
- **Availability** (which checks you can reach now) for Pokémon Emerald.

**Not yet**

- Play for other emulated games.
- Availability for other games. They show a plain "can't work this out" note.
- Free-form list, set and dict options in a player file (plando, item links). They keep their defaults.
- A compact mode.
- SNI (SNES games).
- The archipelago.gg upload path is untested against the live site.

The design is in [`docs/design.md`](docs/design.md) (architecture) and
[`docs/superpowers/specs/`](docs/superpowers/specs/) (UI).

## Install

No release is published yet. To get a build now, run `mise run installer` on the computer you want
to install it on (see [Building installers](#building-installers)), or download the signed Windows
installer from a run of the [Windows signed build](.github/workflows/sign-windows.yml) workflow.

| OS | Package | Signing |
|---|---|---|
| macOS | `pallago.dmg`: drag pallago to Applications. A universal app | Developer ID, notarized |
| Windows | NSIS installer, per user, no admin needed | Azure Artifact Signing from `sign-windows.yml`; local builds are unsigned |
| Linux | AppImage or `.deb` (glibc 2.35+, WebKitGTK 4.1) | Unsigned |

Every package opens `.apemerald` patch files and bundles its own Python. Install
[RetroArch](https://www.retroarch.com) yourself and bring your own ROM. pallago installs the mGBA
core for you. On Linux it finds the official RetroArch build, the Flatpak and distro packages. Play
has been run with a real game on macOS only; Windows and Linux are checked in CI.

A newly signed Windows app can still get a SmartScreen warning until Microsoft has seen enough
downloads of it.

## How it works

```
pallago (Tauri app: a native window that shows web-page screens)
├─ desktop/ui/                  Svelte screens, shown in the OS web view
├─ desktop/src-tauri/           window shell and Tauri commands (what the screens can call)
├─ desktop/crates/pallago-core  the logic in Rust: protocol client, session state,
│                               availability supervisor, Play; no UI code
└─ bundled resources
     ├─ python/                        Python 3.13 for each OS
     ├─ Archipelago/                   pinned Archipelago source + Universal Tracker
     ├─ helper/availability_helper.py  newline-delimited JSON on stdin/stdout
     ├─ helper/play.py                 reads patch files, checks and patches the ROM, runs the game client
     └─ bridge/ra_bizhawk_bridge.py    lets Archipelago's BizHawk client talk to RetroArch
```

The app sends the helper the room's slot data and every item received. The helper rebuilds the
player's world with Archipelago and
[Universal Tracker](https://github.com/FarisTheAncient/Archipelago), and replies with the
locations reachable now. Per-game adapters in `helper/adapters.py` turn the server's slot data into
game options. Only games with an adapter get availability.

## Development

You need [mise](https://mise.jdx.dev) and [uv](https://docs.astral.sh/uv/). mise installs Node and
Rust for the project. On Linux, also install the webkit2gtk and GTK development packages listed in
[`.github/workflows/app.yml`](.github/workflows/app.yml).

```sh
mise run setup     # once: clones Archipelago + Universal Tracker into helper/.dev, builds a venv and the
                   # Secret of Evermore client (the first run takes a few minutes longer: it compiles OpenSSL)
mise run dev       # the app plus a fresh local Pokémon Emerald room
mise run test      # everything CI runs
```

`mise run dev` doesn't fill in the join form. Join `127.0.0.1:38300` as **Bridge**. The terminal
becomes the room's server console:

```
/send Bridge Stone Badge
/exit                      # stops the room and the app
```

| Task | What it does |
|---|---|
| `mise run setup` | Clones Archipelago and Universal Tracker into `helper/.dev`, builds a venv and the Secret of Evermore client (a few minutes longer the first time: it compiles OpenSSL). Once per checkout; skipped for the client when `CI` is set |
| `mise run app` | The app in dev, with the dev helper |
| `mise run dev` | The app plus a fresh local room on `127.0.0.1:38300` |
| `mise run room [player]` | Only the local room, on `127.0.0.1:38300` |
| `mise run test` | Rust fmt, clippy and tests; the screens' type check, component tests and Playwright; helper and packaging tests |
| `mise run covers` | Rebuilds the IGDB cover list (see below). Needs the two IGDB keys |
| `mise run screenshots` | Rewrites the committed screenshots in `desktop/ui/screenshots/` |
| `mise run installer` | Builds this OS's installer into `build/installers/` |
| `mise run dmg` | macOS: builds `build/installers/pallago.dmg` |
| `mise run clean` | Deletes `build/`, keeps `helper/.dev` and `desktop/target` |

`mise run test` writes its screenshots to the ignored `test-results/` folder. Only
`mise run screenshots` changes the committed ones.

Version pins (Python, the Archipelago commit, the Universal Tracker tag) live in
[`helper/pins.env`](helper/pins.env). Development and packaging both read them.

## Game covers from IGDB

ROM games get box art from libretro-thumbnails and PC games from Steam. Every other game, which means
community games and official games with no box art, gets its cover from
[IGDB](https://www.igdb.com/) through a prebuilt list, `desktop/crates/pallago-core/data/library-covers.json`
(game name to IGDB image id). The app ships that list, fetches a newer copy from this repository's `main`
at most once a day, and only ever downloads the images it names. **The app holds no IGDB key and makes no
IGDB API call.**

To refresh the list, run `mise run covers` and commit the new file. It looks up every official and
community game by exact title (see `helper/covers.py` for the matching rules), and takes the keys from
`~/.config/pallago/secrets.env`, outside the repository:

```sh
IGDB_CLIENT_ID=...
IGDB_CLIENT_SECRET=...
```

Get both by registering an application in the [Twitch developer console](https://dev.twitch.tv/console)
(IGDB's API is free for non-commercial use under the Twitch Developer Service Agreement; see the
[IGDB API docs](https://api-docs.igdb.com/)). `helper/covers-overrides.json` fixes games the rule gets
wrong: a game name maps to an IGDB game id, or to `null` for "never a cover". The task needs
`mise run setup` first, for the official game names.

## Building installers

```sh
mise run installer   # this OS's installer: dmg, NSIS .exe, or AppImage and .deb
mise run dmg         # macOS only: build/installers/pallago.dmg
```

### macOS signing

`mise run dmg` signs and notarizes the build when `PALLAGO_SIGN_IDENTITY` is set, and uses an
ad-hoc signature otherwise. Each Mac needs, once:

- a **Developer ID Application** certificate in the login keychain, with
  `PALLAGO_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)"`;
- a notarytool keychain profile named `pallago-notary`. Create it with
  `xcrun notarytool store-credentials pallago-notary` in your own terminal, so the credentials
  never land in a file or a log.

### Windows signing

The [Windows signed build](.github/workflows/sign-windows.yml) workflow signs with Azure Artifact
Signing. It runs when started by hand on `main` or when a `v*` tag is pushed, never on pull
requests. It signs in to Azure through GitHub OIDC, so no secret is stored. It signs the bundled
Python, the app, the uninstaller and the installer, then installs the result to check every
signature. The Azure and GitHub setup is in
[`docs/superpowers/plans/2026-12-12-installers.md`](docs/superpowers/plans/2026-12-12-installers.md).

### Packaging scripts

| Script | What it does |
|---|---|
| `build-runtime.sh`, `build-runtime.ps1`, `build_runtime.py` | Build the portable Python runtime into `build/runtime`. They rerun only when the pins or the helper change |
| `build-tauri-macos.sh` | Builds the universal `pallago.app` and `build/installers/pallago.dmg` |
| `build-tauri-windows.ps1` | Builds the NSIS installer, and signs it when the signing variables are set |
| `build-tauri-linux.sh` | Builds the AppImage and `.deb` in an Ubuntu 22.04 container (Podman) |
| `sign-macos.sh` | Signs each Mach-O under the app one by one, then the app. Never `--deep` |
| `check-bundle.sh` | Runs the bundled helper on both architectures, checks the signature, that the binary is universal, and that the app launches |
| `notarize.sh` | Submits, staples, and requires Gatekeeper to report `Notarized Developer ID` |

## Repository layout

| Path | Contents |
|---|---|
| `desktop/` | The app. `src-tauri/` is the window shell and commands; `crates/pallago-core/` is the logic, with no UI; `ui/` is the Svelte screens |
| `helper/` | The Python availability helper, its adapters, tests and dev setup |
| `packaging/` | Runtime build, installer scripts, signing, notarization |
| `bridge/` | The RetroArch bridge for Archipelago's BizHawk clients, bundled into the app |
| `docs/` | Design docs, UI spec and mockups, implementation plans, evidence screenshots |

## CI

[`ci.yml`](.github/workflows/ci.yml) runs `mise run setup` and `mise run test` on a self-hosted
Apple Silicon Mac for every pull request and every push to `main`, and fails if the tests leave the
working tree dirty.

The other workflows run their Windows and Linux jobs on GitHub-hosted runners, and their macOS
jobs on the same Mac:

| Workflow | Checks |
|---|---|
| `core.yml` | The Rust core on all three OSes |
| `ui.yml` | The screens: type check, component tests and Playwright |
| `app.yml` | Builds the Tauri app on all three OSes |
| `python-xplat.yml` | The Python suites on Windows and Linux (`ci.yml` covers macOS) |
| `runtime.yml` | Builds the portable Python runtime, moves it, and smoke-tests the copy |
| `installers.yml` | Builds, installs, smoke-tests and uninstalls the Windows and Linux installers |
| `retroarch-paths.yml` | Where real RetroArch builds look for cores and core info files, against pallago's paths |
| `sign-windows.yml` | The signed Windows installer. Manual or `v*` tags only |

The repository is public, so a pull request from an outside contributor runs no workflow until a
maintainer approves it.

<!-- overlay: -->
## Stream overlay

pallago can put the room on stream. Advanced → **Stream overlay** turns on a small web server on
`127.0.0.1:38291` (this computer only) that serves four widgets for OBS's Browser Source: item
cards, a multiworld map, a stuck meter and a session recap. Each widget picks its own theme and
options; **Preview** plays made-up items through them. The live feed behind them is documented in
[`docs/overlay-feed.md`](docs/overlay-feed.md), and how themes plug in is in
[`desktop/ui/src/overlay/README.md`](desktop/ui/src/overlay/README.md). In development, run
`npm run build` in `desktop/ui` before `mise run app`, since Tauri serves the overlay pages from
`dist/`.

## Credits

Box art in the Library comes from the [libretro-thumbnails](https://github.com/libretro-thumbnails)
project, downloaded when a game is shown and cached on your computer; PC game art comes from Steam.
