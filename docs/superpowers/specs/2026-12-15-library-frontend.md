# Library as an emulation front end

Status: draft for approval, 2026-12-15. Stream: library-frontend.

## Intent

The Library (Advanced → Library) is a long text list of every ROM game Archipelago patches, with
ROM folders on top and PC games in a separate section below. The owner wants it to look and work
like an emulation front end (RetroArch playlists, ES-DE, Playnite): at a glance, every game the
player can play, with its box art, and for every other game the one thing it still needs.

## Goals

- A grid of game cards with box art, grouped by platform. PC games are a platform like the
  consoles, in the same grid.
- A platform rail, a status filter (Ready to play / Needs something / All) and a search box.
- A detail panel per game with everything the old row offered (Play, the patch and "Choose another
  patch…", where the ROM was found, the PC set-up) and the single next step for a game that needs
  something.
- ROM folder management moves out of the main view into a panel behind a header button.
- Box art downloaded from libretro-thumbnails (ROM games) and Steam (PC games), cached in pallago's
  data folder, with a styled fallback tile that never shows a broken image.
- Keyboard navigation through the grid, visible focus, reduced motion respected; hundreds of games
  stay smooth.

## Non-goals

- Play by myself's pick grid (`PlayAlone.svelte`) stays as it is; `GameCard` is built so it could
  be reused there later (follow-up, not this wave).
- No change to what makes a game playable: that comes from the core (`play_supported`,
  `play_ready`, recipe status), which the rom-onboarding stream is extending in parallel.
- No user-chosen art, no art for unrecognised files, no art settings.
- No change to scanning, matching or the ROM folder rules.

## The screen

Full window width (the 560 px card goes; the window is 900 × 620, minimum 860 × 560).

- **Header:** back to Home, "Library", the search box, a "ROM folders" button with the folder count
  and a scanning spinner, and "Community games…".
- **Platform rail (left, ~150 px):** All, then each platform present with its game count, in a
  fixed order (PC, NES, SNES, N64, Game Boy, Game Boy Color, Game Boy Advance, Other). A list of
  buttons with `aria-pressed`; arrow keys move between them.
- **Status filter (top of the grid):** the existing `Segmented` control, "All · Ready to play ·
  Needs something". Default **All**; in every view ready games sort first, then needs-something,
  then the rest, alphabetical inside each.
- **Grid:** under "All" platforms, one shelf per platform with a small heading; with one platform
  chosen, one shelf. Cards ~128 px wide, cover 3:4, name (two lines max), and a status pill with
  text and icon (never colour alone): "Ready" (accent), "Needs ROM" / "Set up" / "Install in Steam"
  (muted), or "Not in pallago yet" (muted, the card's cover desaturated but the text at full
  contrast).
- **Status groups:**
  - *Ready to play:* `play_ready`, or a recipe with status `ready`.
  - *Needs something* (there is a step the player can take): a checkable, play-supported ROM game
    with no ROM ("Add the folder with its ROM"); a recipe `notFound` ("Install it in Steam first"),
    `found` or `setUpAgain` ("Set it up").
  - *Everything else* only shows under All: ROM games pallago can't start yet (ROM found or not),
    ROMs Archipelago can't check, recipes that mismatch or have nothing for this OS. Each says why
    in the detail panel.
- **Detail panel:** a drawer from the right over the grid (~320 px), opened by clicking a card or
  Enter on it. Focus moves into it, Escape or the close button closes it, focus returns to the
  card. Contents: large cover, name, platform; the primary action (Play / Set up… / Add folder…) or
  the reason there is none; for ROM games the ROM's location (file, zip entry, note) and the patch
  with "Choose another patch…"; for PC games the recipe status line and "Set up…" / "Details…"
  (which open the existing Recipe screen); a small credit line under the cover ("Box art:
  libretro-thumbnails" or "Art: Steam") when downloaded art is shown.
- **ROM folders panel:** the same drawer, from the header button: the folder list with Remove, Add
  folder…, Rescan, the "Found N ROMs · M unrecognised files" summary, and the unrecognised files
  list (first 100, "and N more"), all as today.
- **States:** empty (no folders: the grid still shows every game, each ROM game "Needs ROM", and a
  one-line banner above the grid with "Add folder…"); scanning (spinner on the folders button and
  "Looking for ROMs…" in the banner, grid stays usable); the game list failed (the error in the
  banner, PC games still shown); filtered-empty and search-empty ("No games match 'xyz'" with a
  "Clear search" / "Show all" button); art loading (the fallback tile with a soft shimmer, still
  under reduced motion); art failed or offline (the fallback tile: platform colour, platform icon,
  game name).
- **Keyboard:** Tab reaches search, rail, filter and then the grid as one stop (roving tabindex);
  arrow keys move through the grid by row and column, Home/End jump, Enter opens the detail.
  `:focus-visible` ring from the app's tokens. Hover lift reuses the `LiftCard` feel (tilt off
  under reduced motion).
- **Long library:** cards use `content-visibility: auto` with an intrinsic size, so offscreen
  cards cost no layout or paint, and art loads only for cards that enter the viewport. No
  virtualisation library. A fake "long" scenario with 400 games proves it.

## Box art

### Name match

Archipelago's catalog gives the game name and ROM file ending, not No-Intro names. Today it lists
21 ROM games (`catalog.py roms`, Archipelago 0.6.9). A data file in the repository,
`desktop/crates/pallago-core/data/library-art.json`, maps each catalog game name to its
libretro-thumbnails name, or `null` for a game deliberately without art:

```json
{ "A Link to the Past": "Legend of Zelda, The - A Link to the Past (USA)",
  "Pokemon Red and Blue": "Pokemon - Red Version (USA, Europe) (SGB Enhanced)",
  "SMZ3": null }
```

The libretro system folder comes from the game's platform, which `library.rs` derives from the
ROM file ending (`.nes`, `.sfc`, `.z64`, `.gb`, `.gbc`, `.gba`; anything else is "other" and gets
no art). The names are written already in libretro's file-name form (its `&*/:\`<>?\|"` → `_`), and
I check each one returns 200 once by hand when writing the file. SMZ3 (a two-game combo) has no
single cover and is `null`; Pokemon Red and Blue uses Red.

Checked by tests:
- Python (`helper/test_catalog.py`, which already runs the real `catalog.py`): the keys of
  `library-art.json` equal the set of games `catalog.py roms` lists. An Archipelago update that adds
  or renames a ROM game fails this test until someone adds the entry (or a deliberate `null`).
- Rust: the file parses, and every value is a non-empty name without a path separator.

Something better was considered: matching by ROM MD5 against libretro-database's DATs, which would
need no hand-written names. It needs a large data file or a run-time download of the DATs for 21
games; the hand-kept file is smaller and the Python test keeps it honest.

### PC games

From the recipe's `steam_app`: `https://cdn.cloudflare.steamstatic.com/steam/apps/<id>/library_600x900.jpg`,
Steam's portrait library capsule, so PC cards have the same 3:4 shape as box art (owner decision
1 below). A recipe without `steam_app` gets the fallback tile.

### Download and cache (`library_art.rs`)

- New Api method `library_art(game) -> Option<String>`: the cover for a ROM game name or a PC game
  name, as a `data:` URL, or None for "show the fallback tile". Tauri command `library_art`;
  `backend.libraryArt(game)` in the screens.
- Order: the mapping (None at once for unmapped or "other"), then the cache, then the network.
- Cache: `<data folder>/art/<md5 of the URL>.png|.jpg`. A 404 writes a `<md5>.none` marker so a
  missing cover isn't asked for again; offline or other failures write nothing and are retried the
  next time the card is shown in a new session (the screen remembers a failure for its lifetime).
- Downloads go through the existing `Fetch` seam. The URL's host must be on an allow-list
  (`raw.githubusercontent.com`, `cdn.cloudflare.steamstatic.com`); the body must be 200, at most
  2 MiB, and start with the PNG or JPEG magic bytes, else it is dropped. At most four downloads run
  at once (a tokio semaphore). The `Fetch` seam returns the whole body, so the cap is checked after
  the download; that is the same as the recipe downloads and acceptable for images.
- Nothing is fetched for a game the player can't see: the core fetches only when the screen asks,
  and the screen asks only when a card enters the viewport (an `IntersectionObserver` action), once
  per game per screen visit.
- **How the webview gets the image under the CSP:** the CSP already allows `img-src 'self' data:`;
  the command returns a `data:` URL, so the CSP and the Tauri config don't change and no file path
  or asset protocol scope is opened to the webview. Covers are 50–500 KB and only visible ones are
  loaded, so the base64 overhead over IPC is small.
- Credits: the detail panel's credit line, and a line in `README.md`'s credits section if it has
  one (else under the Library's description there).

## Files

Core (Rust):
- `library_art.rs` (new): the mapping, URL building, allow-list, cache, validation, semaphore.
- `data/library-art.json` (new).
- `library.rs`: `Platform` from the ROM ending; `LibraryGame.platform`.
- `api.rs` (in `// library-frontend:` blocks): `Platform` enum, `LibraryGame.platform`,
  `Api::library_art`.
- `app.rs`: `library_art` (looks the name up in ROM games, then recipes' `steam_app`).
- `lib.rs` module line; `desktop/src-tauri/src/main.rs`: the `library_art` command.

Screens:
- `screens/Library.svelte`: rewritten.
- New in `lib/`: `GameCard.svelte`, `GameDrawer.svelte` (the drawer shell, used by detail and
  folders), `GameDetail.svelte`, `RomFolders.svelte`, `art.ts` (the viewport action and per-visit
  memo), `platforms.ts` (label, icon, colour pair, order).
- `Icon.svelte`: two new icons (gamepad, monitor).
- `api.ts`, `backend.ts`, `fake/fake.ts`, `fake/sample.ts`: `platform`, `libraryArt`, fake covers
  (small generated SVG covers, no real art in the repo), scenarios `libraryLong`, `artFail`, and
  `hold=art`.
- `e2e/states.ts`: library states; `keyboard.spec.ts`/`room.spec.ts` where they touch the Library.
- Helper: `helper/test_catalog.py` (the mapping test).

## Tests and proof

- Rust, fakes only (`FakeFetch` from `testing.rs`, temp data dir): unmapped game → None with no
  fetch; cache hit → no fetch; a fetched PNG is cached and returned as `data:image/png;base64,…`;
  404 → None and a `.none` marker, no second fetch; offline → None and a retry fetches; an
  oversized body, a non-image body, and a URL off the allow-list → None and nothing cached; PC game
  → the Steam URL; platform from each ending; the data file is well-formed.
- Python: the mapping covers exactly the catalog's ROM games.
- Screen states (light and dark screenshots): `library-empty`, `library-scanning`, `library-mixed`
  (ready, needs ROM, can't be checked, not in pallago yet, PC set up and not set up),
  `library-filtered` (one platform, Ready to play), `library-search-empty`, `library-detail-rom`
  (ready ROM game with patch), `library-detail-pc`, `library-art-loading`, `library-art-failed`,
  `library-long` (400 games), `library-folders` (the folders panel with unrecognised files), and
  `library-long-names` kept for the geometry check. Existing states that the change retires
  (`library-play`, `library-zip`, `library-unrecognised`, `library-pc-games`) become these.
- Keyboard spec: Tab into the grid, arrows move, Enter opens the detail, Escape closes and focus
  returns to the card. Axe checks stay green.
- `mise run test` green; I look at every new screenshot in light and dark myself.
- Not verified without the owner: real downloads in the running app against the live hosts (I can
  run `mise run app` here and watch covers arrive, which writes only to the dev data folder; that
  is pallago's data folder on this Mac, so I'll ask first).

## Decisions for the owner

1. **PC art shape.** Steam's portrait library capsule (600 × 900, same shape as box art) or the
   header image the brief named (460 × 215, landscape, would be cropped or letterboxed in a 3:4
   card). *Recommend portrait.*
2. **Default status filter.** All, sorted ready first (shows the whole library, as the goal says),
   or Ready to play. *Recommend All.*
3. **Games pallago can't start yet** (most ROM games until rom-onboarding lands). Show them only
   under All with a "Not in pallago yet" pill, or hide them unless searched. *Recommend show under
   All*: the owner's goal is seeing everything available.
4. **Running the real app once to watch covers download**, which writes cached covers into
   pallago's data folder on this Mac (`~/Library/Application Support/pallago/art/`). *Recommend
   yes*; the files are only cache and can be deleted.
