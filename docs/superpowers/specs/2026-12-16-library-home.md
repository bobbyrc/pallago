# The Library as pallago's first screen

Status: approved 2026-12-15, with the owner's decisions recorded at the end. Stream: library-home.

Mockups (screenshots of a throwaway prototype on the fake backend, light and dark):
`docs/superpowers/specs/mockups/library-home/`. They show the shape, not final pixels. `a-shelf-*` and `b-home-*` show
alternatives the owner rejected; do not build from them.

## Intent

The owner, 2026-12-15, as a "maybe": "Maybe we should swap the order of flow so that the first
screen is the Library. Up top can be recent Archis. When the user chooses a game they get the
options of 'Play By Myself' or 'Play with Friends'."

Today Home is goals-first (`2026-12-13-goals-first-flows-design.md`): three goal cards and a
Continue list. Each goal opens a step that asks the player to pick a game from a plain grid, while
the real list of games (covers, platforms, what each needs) sits under Advanced → Library. A player
who knows which game they want has to say how they want to play before they can see it. This
design puts the game first: the Library is the first screen, and the goal is chosen on the game.

This reopens the goals-first decision on its Home only. Its other decisions stand: a newcomer is
the audience, pallago remembers games, the start stops at Launch game, one game per start.

## Goals

- Opening pallago shows the player's games: the Library grid, with the games they started on top.
- Choosing a game offers **Play by myself** and **Play with friends**; either goes straight to the
  existing Settings step with the game already picked. No pick step on those paths.
- **I was invited** stays one obvious action on the first screen, since an invited player has not
  chosen a game.
- A game that needs something says the one thing and offers the one action; a game pallago can't
  start says so. Driven only by `play_supported` / `play_ready` and recipe status, so the console
  streams' new games appear with no change here.
- Nothing reachable today becomes unreachable; no screen is left orphaned.

## Non-goals

- No change to Settings, Starting, Invite, I was invited, the tracker, Play, Recipe or Community.
- No change to what makes a game startable (core), to scanning, or to box art.
- No core changes: the remembered games (`games()`, `SavedGame`) already carry what the strip shows.
- Picking several linked games (see decision 3).

## The first screen (recommended: option A)

Mockups: `a-strip-*.png`, `a-first-run-*.png`.

The Library screen, promoted. Same rail, status filter, shelves, cards, drawer and keyboard model
as `2026-12-15-library-frontend.md`; what changes:

- **Header:** pallago's mark and "Your games" (replacing "← Home", the books tile and "Library"),
  the search box, "ROM folders (n)", and an outlined **I was invited** button with the envelope
  icon. "Community games…" leaves the header; it stays in the Advanced menu, where it already is.
  The Advanced menu stays in the title bar (floating at top right on Windows and Linux), minus its
  "Library" entry.
- **Continue strip** (the "recent Archis"), above the status filter: the games pallago remembers,
  most recent first, up to three in one row of equal cards. Each card: a small cover (the same
  `CoverArt` and art cache as the grid), the title, one meta line ("By myself · 1 d ago", "With
  friends · 2 h ago", "Inviting friends", or "Starting…"), and, once the tracker has seen checks,
  a progress bar with "62 of 480". The whole card is one button named "Continue <title>"; it does
  what Continue does today (a game still collecting friends opens Invite, the rest open the Play
  step). With more than three, "All N games you started" below the row shows the rest in more rows
  and turns into "Fewer games". Forgetting a game stays in the Play step's Details, as today.
- **First run** (no remembered game has been played yet): no strip. In its place one short note,
  the "New here?" text Home shows today, rewritten for this screen: "Pick a game to play. pallago
  shuffles where the items in your game are hidden… Choose a game to play it by yourself or with
  friends. It is built on Archipelago, a free community project." It disappears once a game has
  been played, the same rule as today.
- **No ROMs and no PC games:** nothing new to build. The grid already lists every game Archipelago
  supports, each ROM game "Needs ROM", with the banner "Add the folders where you keep your ROMs…
  Add folder…" above it, and PC games say "Install in Steam". The first-run note plus that banner
  is the empty state: two things to read, one button.
- **Dropping a file** anywhere on the screen works as on today's Home: a patch file opens I was
  invited with it, a `.apworld` opens Community's confirmation, a `.yaml` shows the "Host a game
  with this" note, anything else "pallago can't open <name> here."
- The status filter stays **All** by default (decided for the Library on 2026-12-15).
- The grid rescans the ROM folders the first time it is shown in a run of the app, not on every
  return to the first screen (it is now visited far more often). The ROM folders panel's Rescan
  button stays.

## Choosing a game: the drawer

Mockups: `a-drawer-ready-*.png`, `a-drawer-needs-rom-*.png`, `a-drawer-pc-setup-*.png`.

Clicking a card (or Enter on it) opens the existing detail drawer. Its action area becomes:

| The game | Pill | Drawer actions |
|---|---|---|
| ROM game, `playReady` | Ready | **Play by myself** (primary), **Play with friends** (secondary), both full width; then the ROM's location as today. Quiet link "Play a patch file…" (the old Play-with-a-patch path for people who have one), and when a patch was opened before, "Patch: <name>" with "Play this patch". |
| ROM game, `playSupported`, checkable, no ROM | Needs ROM | "pallago needs your ROM of this game. Add the folder you keep it in; pallago only reads it." **Add a ROM folder…**, then "Then you can play it by yourself or with friends." When the scan finds it, the drawer (which is live) shows the two play buttons. |
| ROM game, not checkable | ROM can't be checked | As today: why, no action. |
| ROM game, not `playSupported` | Not in pallago yet | "pallago can't start this game yet." No action. |
| PC recipe `ready` | Ready | The two play buttons, and a quiet "Setup details…" (Recipe screen). |
| PC recipe `found` / `setUpAgain` | Set up | The two play buttons, with "pallago adds Archipelago to it when you start, after asking you." (the start's permission step already does this), and "Setup details…". |
| PC recipe `notFound` | Install in Steam | "Install it in Steam first, then come back." Quiet **Choose its folder…** (moved here from the old pick step). |
| PC recipe `mismatch` / `unsupported` | as today | As today. |

Only the two play buttons are new; every other line exists today in `GameDetail` or the old pick
step. The play buttons appear exactly for the games the old pick step listed as playable
(`playReady` ROM games and recipes `ready`, `found`, `setUpAgain`), so the start flow behind them
is unchanged.

**Handing over.** Play by myself opens the existing Settings step (`PlayAlone` step 2) with the
game picked: the step bar shows "Pick a game" done, and Back returns to the first screen. Play with
friends opens the same step on the friends path (`withFriends`, "Next" goes to Invite), skipping
the "Play with friends" fork. The Escape key on the Settings step returns to the first screen.

## Where everything else goes

| Today | In this design |
|---|---|
| `Home.svelte` | Deleted. Its Continue list becomes the strip, its drop handling and "New here?" text move to the first screen, its three goals become the drawer's two buttons and the header's I was invited. |
| Play by myself's pick step | Gone from that path (the drawer is the pick). |
| Play with friends' fork (`FriendsFork.svelte`) | Deleted: "I'm setting it up" is the drawer's Play with friends; "A friend is setting it up" is the header's I was invited. |
| Play with friends' pick step | Gone (the drawer is the pick). |
| I was invited → "I don't have a link yet" pick step (`PlayAlone forFriend`) | Kept as is: the invited player is in the middle of another flow and picks the game they will bring. The pick step's code stays only for this path. |
| Advanced → Library | Removed from the menu: the Library is the first screen. |
| Library's "Community games…" | Advanced → Community games (already there). |
| Recipe and Community "back" | Go to the first screen (today they go to the Library, which is now the same place). |
| "Open the library" / "More games…" on the pick step | Back to the first screen. |

Every other Advanced item (Player file, Host a game, Join by address, Community games, Stream
overlay, Twitch) is unchanged. The tracker still replaces the first screen while in a room.

## Alternatives for the owner

### Decision 1: what the first screen is

- **A. The Library is the whole first screen (recommended).** Mockups `a-strip-*`. One place to
  find, pick and continue a game; the screen the owner asked for. Costs the full window width for
  the grid and loses the big friendly "What do you want to do?" hero.
- **B. A Home that leads with the Library.** Mockup `b-home-*`. Home keeps the hero ("What do you
  want to play?"), then the Continue list, a row of the ready-to-play covers (up to five), "All
  games (22) →" to the full Library, and an I was invited row. Gentler for a newcomer with few
  games, but it is two places to pick a game, a game that needs a ROM is one click further away,
  and it keeps a Home screen to maintain.

### Decision 2: how the recent games look (for A)

- **Strip (recommended).** Mockup `a-strip-*`. Wide cards with a small cover, meta line and
  progress, three in a row: reads as "where I left off", clearly different from the grid below,
  and uses ~90 px of height.
- **Shelf.** Mockup `a-shelf-*`. A first shelf of full cover cards with a progress bar under each:
  consistent with the grid, but ~220 px tall (it pushes the grid below the fold at the minimum
  window size) and easy to mistake for more of the grid.

### Decision 3: picking several linked games

The goals-first spec described "picking several links them", and the owner decided on 2026-12-13
to build one game per start first; it was never built. Options:

- **Drop it from the first screen for now (recommended).** One game per start, as today. When the
  tracker can follow several games, it comes back as "Add another game" on the Settings step,
  which works the same from the drawer.
- **A "Pick several" mode on the grid.** A toggle that puts checkboxes on the ready cards and a bar
  at the bottom ("Play these 2 by myself" / "with friends"). Visible now, but it needs core work
  (one start for several titles) that does not exist.

## Files

Owned by this stream:
- `desktop/ui/src/screens/Library.svelte`: header, Continue strip, first-run note, file drops,
  rescan once per run; new props for continue, invited, solo/friends hand-over, drops.
- `desktop/ui/src/lib/GameDetail.svelte`: the action table above.
- `desktop/ui/src/App.svelte`, `desktop/ui/src/lib/routing.ts`: the first screen is the Library;
  `solo` and `friendsPick` carry the picked game; `friends` and `library` destinations go;
  Recipe/Community/pick-step backs go to the first screen. Changes marked `// library-home:`.
- `desktop/ui/src/screens/PlayAlone.svelte`: an optional `pick` prop that opens step 2.
- Deleted: `desktop/ui/src/screens/Home.svelte`, `desktop/ui/src/screens/FriendsFork.svelte`.
- `desktop/ui/src/lib/fake/*`: a scenario with remembered games and found ROMs together, if the
  existing ones can't express it.
- `desktop/ui/e2e/states.ts`, `words.spec.ts`, `keyboard.spec.ts`, `room.spec.ts`,
  `moments.spec.ts` where they go through Home; `desktop/ui/tests/*.test.ts` that render Home;
  `desktop/ui/screenshots/`.
- Docs: `2026-12-13-goals-first-flows-design.md` marked superseded in its Home and pick sections;
  `README.md`'s screen list.

Not owned, needs the coordinator's agreement: `desktop/ui/src/lib/AdvancedMenu.svelte`, one line
(remove the "Library" entry).

## Tests and proof

- Component (`tests/screens.test.ts` style, Vitest + jsdom): the drawer shows the two play buttons
  exactly for `playReady` ROM games and recipes `ready`/`found`/`setUpAgain`, and the right single
  action otherwise; the strip card's click routes like Continue (collecting → Invite).
- `logic.test.ts`: routing for the new destinations.
- Playwright states, light and dark, each with axe: `home-first-run`, `home-continue` (strip),
  `home-all-recents`, `home-no-games` (no folders, the banner), `home-drawer-ready`,
  `home-drawer-needs-rom`, `home-drawer-pc-found`, `home-drawer-not-yet`, `solo-settings` and
  `friends-pick` reached from the drawer; the `home-*`, `friends-fork`, `solo-pick*` and
  `library-*` states replaced accordingly (library states keep their names where the screen is the
  same).
- Keyboard spec: from launch, Tab to a card, Enter, Tab to Play by myself, Enter, reach Settings,
  Escape back; Tab to I was invited; Tab to a Continue card.
- Words spec: the new copy has no Archipelago machinery words on the main path.
- `mise run test` green; I look at every new screenshot in light and dark.
- No live run: nothing here touches RetroArch, ROM files or the data folder beyond what the fake
  covers.

## Decisions (approved by the owner)

1. First screen: **A, the Library is the whole first screen.** B (`b-home-*`) is rejected.
2. Recent games: **the strip** of wide cards with progress. The shelf (`a-shelf-*`) is rejected.
3. Several linked games: **dropped for now**, one game per start. No "Pick several" mode.
4. The coordinator agreed to the one-line change in `AdvancedMenu.svelte` (the "Library" entry).
5. Implementation detail: "rescan once per run" means once per backend connection (a `WeakSet` of
   backends), so each test's fresh fake backend still rescans.
