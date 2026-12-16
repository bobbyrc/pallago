# Goals-first flows: pallago for someone who has never used Archipelago

Status: draft for approval, 2026-12-13. Its Home and the pick steps of Play by myself and Play with friends are superseded by `2026-12-16-library-home.md` (2026-12-15): the Library is the first screen and the game is chosen there.

The reference for the flow is the clickable mockup the owner approved:
`docs/superpowers/specs/mockups/flows-mockup.html` (the builder commits it from the coordinator's
scratch copy). Its look follows the polish pass (`2026-12-13-polish-pass-design.md`), which this
design builds on and does not change.

## Intent

On 2026-12-13 the owner, who wrote the product brief but had never set up a game by hand, tried to
play Stardew Valley alone with a build from main. He needed help at every step. To play one game
by himself he had to:

1. make a "player file" and save it (the save dialog put it in a folder he could not find);
2. open Host, drop that same file back in, and choose where the game runs;
3. open Library, find the game and set it up;
4. type an "address" and a "slot name" that pallago itself had created a minute earlier.

Each step lives on a separate screen named after a piece of Archipelago's machinery. The app
assumes the player knows the pieces and the order. A newcomer arrives with a goal ("I want to play
this game") and finds no screen for it. Home's first words are "Drop your patch file here".

The owner's words: understanding "how to navigate the app, host a game, what the address and slot
are, etc. was all very confusing and I only knew how to do it with your help"; "we will probably
have to redesign some of the app, flows, etc. to make things easier and more intuitive".

## Who it is for

Decided by the owner: **a total newcomer**, who has never used Archipelago and may be alone. They
pick a game and pallago does the rest. If that works, people joining friends get an easier path
too. People who already know Archipelago keep access to every screen they have today.

## Goals

- From a fresh install, a newcomer who owns a supported game gets from opening pallago to playing
  it, alone, without help and without meeting the words player file, YAML, room, slot, seed,
  patch or host.
- pallago never asks the player to carry something from one screen to another: no saving a file to
  drop it back in, no retyping an address pallago made.
- Every path ends in the tracker with the game running, or says plainly what is missing and offers
  the one action that fixes it.
- Coming back the next day is one click ("Continue").
- Nothing an experienced player can do today is lost.

## Non-goals

- The lobby service that lets friends join by one link and pick games live. The owner chose it,
  as its own project after this one. This design leaves a clean seam for it.
- New game support, new recipes, new option presets beyond what "Settings" below needs to work.
- Changing the tracker, items, hints, chat, the overlay or Twitch.
- Accounts, sign-in, or any pallago server.

## Anti-goals

- A wizard that hides a failure. If generation, hosting, setup or launch fails, the player sees
  which step failed, why, and what to do, on the same screen.
- Doing something to the player's computer without asking: adding files to a game folder still
  needs the explicit permission step the recipes design requires, shown inside the flow.
- Two competing ways to do the same thing on the main paths. The old screens stay, but under
  Advanced, not beside the goals.
- Hiding Archipelago so well that a player cannot get community help. The real terms and values
  are always one click away under "Details".

## Constraints

- The core has most of the pieces this flow strings together, but not all (see "Core changes"
  for the four that are new): making a settings file in memory
  (`player_file_yaml`), hosting (`host_add`, `host_create` with a route of this computer or
  archipelago.gg), opening a patch and launching RetroArch (`play_*`), PC game setup and launch
  (`recipe_*`), knowing which games this computer can play (`library`, `recipes`), joining
  (`look_up_room`, `join`) and recent rooms.
- Archipelago needs every player's settings before a room can be generated. pallago has no server.
- PC games connect in their own way. Stardew's mod asks for the server and name on its new-farm
  screen (`connect.how: manual` in the recipe); pallago cannot type them in. ROM games played
  through RetroArch are connected by pallago with no in-game step.
- `pallago-core` stays UI-free and tested; `mise run test` green; screenshots for every state.
- The polish foundation (tokens, shared parts, motion rules, the lib README) is the visual
  contract. The three follow-up polish streams are on hold until this design settles which
  screens exist.

## Approaches

- **A. Goals first. Chosen by the owner.** Home asks what the player wants to do, and each answer
  is one guided path in which pallago assembles the machinery. Today's screens become steps inside
  the paths and stay reachable under Advanced.
- **B. A guide on top of today's app.** First-run walkthrough, prefilled fields, explanations.
  Much less work, but the newcomer still has to learn the concepts.
- **C. One "Quick play" tile** beside today's Home. Fixes the solo case cheaply and leaves two
  competing ways to do everything.

## What the owner decided

- The audience is a total newcomer.
- Approach A.
- Friends will eventually join through a pallago lobby service, built as a separate project after
  this one.
- The mockup's shape is right.
- "Play by myself" sets up and tracks **one game** in the first version. Picking several linked
  games is a follow-up, once the tracker can switch between a player's games. Where the text below
  or the mockup says "one or more", build one.
- The design was approved on 2026-12-13.
- 2026-12-14, after the first real run: the start never launches a game by itself. It stops once
  the game is online and set up and offers Launch game, with Open the tracker as the quiet second
  action, for solo, friends and invited games.
- 2026-12-14: a remembered PC game offers "Remove setup" beside "Forget this game" in its Details
  on the Play step, which opens the existing PC game setup screen for its recipe. Removal itself
  is not reimplemented.

Everything else here is the designer's proposal.

## Design

### The idea: a "game" pallago remembers

Today the player holds the state: a file here, an address there. In this design pallago holds it.
A **game** is one thing pallago remembers: who is playing which title with which settings, the
shuffled result, where its room runs, and how far along it is. Home's Continue row lists games.
Starting, resuming, and (later) the lobby all act on a game. In Archipelago's words a game is a
multiworld; that word appears only under Details.

A game is stored in pallago's data folder. It records, per player, the title and settings, and for
the local player how that title is started (a ROM game through RetroArch, or a PC game recipe).

### Home

*Superseded by `2026-12-16-library-home.md`: the first screen is the Library, with the remembered games as a Continue strip on top.*

"What do you want to do?" with three goals and a Continue list:

- **Play by myself**
- **Play with friends**
- **I was invited**
- **Continue:** the games pallago remembers, most recent first, each with its titles, who it is
  with, progress and a Continue button. Up to three are shown, then "All games".
- A two-sentence explanation of what pallago is, shown until the player has finished starting
  their first game.

Dropping a file anywhere on Home still works and is routed by what the file is: a patch file opens
"I was invited" at the play step; a settings file (`.yaml`) offers "Host a game with this" under
Advanced; a community game file (`.apworld`) opens its install confirmation as today.

**Advanced** (in the title bar) opens today's screens unchanged: Player file, Host, Join by
address, Library, Community games, Stream overlay, and Twitch when it exists.

### Play by myself

*Step 1, Pick games, is superseded: the game is chosen on the first screen (`2026-12-16-library-home.md`).*

1. **Pick games.** A grid of the titles pallago can run on this computer right now (a ROM it has
   found, or a PC game it has found and has a recipe for), then titles that need one thing, each
   with that one action ("Needs its ROM · Add it", "Install the game in Steam first"), then "More
   games" which opens the full list with what each needs. One or more may be picked; picking
   several links them, with one line saying what that means. If nothing is runnable, the screen
   leads with how to add a game instead of an empty grid.
2. **Settings.** Per picked title: "Recommended" (Archipelago's own defaults, which every game
   has) and "Let me choose" (today's full options editor, inline). A game may also carry named
   presets such as "Short"; the choice appears only for games that have one. The player's name is
   asked once, prefilled from last time, checked by the existing name rule.
3. **Play.** One screen runs the steps in order and shows each one's state:
   - *Shuffling your game:* make the settings in memory and generate.
   - *Starting your game's room:* host on this computer. No file is saved by the player and
     nothing is retyped.
   - *Setting up <title>:* for a PC game, the recipe's setup, pausing on the permission step with
     the list of what will change; for a ROM game, the existing checks (RetroArch found, core
     installed, ROM matches), each with its existing fix action shown in place.
   - *Launching <title>:* once the game is online and set up, the start stops. The screen shows
     what the player needs (for a title with an in-game step, what to type, with copy buttons)
     and a primary **Launch game** button. The title starts only when it is pressed, already
     pointed at the room where the title allows it. A quiet **Open the tracker** opens the
     tracker without launching, for a game that is already running. (Owner decision, 2026-12-14.)
   - The tracker joins once, before Launch game is offered; launching never joins again.
   With several titles picked, the screen sets each one up and offers a Launch button per title;
   it does not start them all at once.

A step that fails stops the list, turns that row into the error with its cause and one action
(retry, choose another folder, open the logs), and keeps the finished steps finished.

### Play with friends

*The fork is superseded: Play with friends is offered on the chosen game, and I was invited is on the first screen (`2026-12-16-library-home.md`).*

A fork: **I'm setting it up** or **A friend is setting it up** (which is "I was invited").

Setting it up, until the lobby service exists:

1. The host picks their own title and settings exactly as in "Play by myself".
2. **Invite your friends.** The screen gives the host a short message to send ("Open pallago,
   choose 'I was invited', then 'I don't have a link yet', pick your game, and send me the file it
   gives you") with a copy button, and a "Who's in" list. Each file a friend sends is dropped on
   this screen and appears in the list with the friend's name and title. The host is already in
   it.
3. **Where it runs:** archipelago.gg (recommended for friends in other places) or this computer,
   with the existing one-line explanation of each.
4. **Start the game.** pallago generates and hosts, then shows the one link to send everyone, and
   continues into the host's own Play step.

When the lobby service exists, step 2 becomes one link and a live list, and nothing else in the
path changes. That is the seam: step 2 produces "the set of players and their settings", by file
today and by lobby later.

### I was invited

One box that takes whatever the friend sent:

- **A room link or address:** look it up, show who is in it, ask "Which one are you?" (a link
  gives the list; a bare address gives none, so the name is typed), and continue to the Play step
  for that title.
- **A patch file:** go straight to the Play step for its title.
- **"I don't have a link yet":** the friend is still collecting players. Pick a title and
  settings as in "Play by myself", and pallago produces the one small file to send to the host,
  with "Show in folder" and "Copy file", saved to Documents by default, and a line saying to come
  back here with the link the host sends.

### Continue

Opens the game where it left off: starts its room again if pallago hosts it and it is not running,
offers Launch game for the title (it never launches by itself), and opens the tracker. If the room
is hosted elsewhere and cannot be reached, it says so and offers to retry.

### Words

Main paths use plain words: game, settings, your name, invite, link. "Details", available on the
Play step and on a game's row, shows the Archipelago terms and values (room address, slot name,
password, seed) with copy buttons and "Save my settings file". Error messages name the plain thing
first and may add the Archipelago term in brackets.

### What happens to today's screens

| Today | In this design |
|---|---|
| Home (drop zone and five tiles) | Replaced by the goals Home |
| Player file | The Settings step; the full screen stays under Advanced |
| Host | The friends path's steps 2 to 4; the full screen stays under Advanced |
| Join | "I was invited"; join by address stays under Advanced |
| Play (ROM games) and Recipe (PC games) | The Play step shows their rows and actions; each stays reachable from Library |
| Library, Community games, Stream overlay | Library: the first screen (`2026-12-16-library-home.md`). Community games and Stream overlay: under Advanced, unchanged |
| Tracker and its sections | Unchanged |

### Core changes

- A stored list of games, with create, list, resume and forget, in a `// flows:` block of the
  contract, and a single "start this game" operation that runs the steps above and reports each
  step's state as an event. It is built from the existing host, play and recipe code, not a second
  implementation of them.
- The save dialog defaults to Documents (issue #34; the default lives in the Tauri shell,
  `main.rs`, not the core).

The builder check (2026-12-13, against origin/main) found that four things the flow needs do not
exist yet. They are new core work, not stringing together. The designer's calls on each:

- **Hosting without a file the player saved.** `host_add` and the helper's `generate` take paths.
  pallago writes the settings file itself into the game's own folder in its data folder and
  passes that path. No new "from text" entry point.
- **A solo ROM game's patch file.** Generation returns only the multiworld zip; the per-player
  patch is inside it and nothing extracts it. New: pull the local player's patch out of the zip
  into the game's folder, then `play_open` it and set the room address with
  `play_set_room_address` (a generated patch names no server). A PC game has no patch; its game
  record carries only the recipe id, address and name.
- **One hosted room at a time.** `HostService` is a single state machine and stays one. Starting
  or continuing a game while another room runs on this computer asks "Stop <other game>'s room
  and start this one?". Collecting friends' files for a new game while a room runs is allowed;
  only generating and serving is exclusive.
- **Resuming.** The game record keeps what is lost today when pallago quits: the zip's path, the
  room password, the port, the player's name, and for archipelago.gg the room link.
  - This computer: serve the kept zip again on the same port. If the port is taken, use another
    and say that the address friends use has changed, with the new one to copy.
  - archipelago.gg: "reach" means the existing wake-and-reread (`fetch_room` on the stored link),
    because a sleeping room comes back on a new port. A room that no longer exists says "This
    game's room is gone from archipelago.gg" and offers to forget the game.

Other calls from the same check:

- **Who connects the tracker.** The start operation joins once, with the stored name and
  password, after the room is up. `recipe_play` already joins the tracker itself; when the session
  is already in that room as that player it must not join again.
- **The start operation belongs to the core, not the screen.** It keeps running if the player
  leaves the screen, can be cancelled, and shows as "Starting…" on the game's Continue row.
- **A friend's file is checked when it is dropped** on "Who's in", using the existing inspect: an
  unknown game or a duplicate name is refused there, naming the game the host would have to add,
  not after the host clicks Start.
- **A room lookup does not say which slots are taken.** "I was invited" lists every player in the
  room and asks "Which one are you?". A bare address returns no list, so it asks for the name.
- Games are stored in their own file beside `settings.json`.
- Recipes' Play prefill and disabled-reason are being done in the `recipes-fixes` stream; this
  design relies on them.

### Tests and proof

- Core: the start operation's step sequence and each failure, with the existing fakes; a game
  survives a restart; resume restarts the room.
- Screens: every state in `e2e/states.ts` with screenshots; the keyboard spec covers each path end
  to end without a pointer.
- **The proof that matters: a newcomer test.** Before release, someone who has not used
  Archipelago is given a fresh install and one sentence ("play Stardew Valley by yourself") and
  observed. Any point where they stop or ask is a defect. The owner's own run is the first of
  these; it cannot be the last, because he now knows the flow.

## Order of work

1. This design builds on the polish foundation and on `recipes-fixes`; it starts after both
   merge.
2. First stream: the core "game" and start operation, Home, and "Play by myself". This alone
   fixes what the owner hit.
3. Then, in parallel: "I was invited", and "Play with friends".
4. Then the held polish streams restyle whatever screens remain unchanged.
5. The lobby service is brainstormed as its own project.

## Left to the builder

- How a game is stored, and its exact contract types.
- The layout of each step within the mockup's shape and the polish system.
- The wording of each error, following "Words" above.
- Whether "Let me choose" is inline or a sheet.

## Open risks

- **In-game steps.** Stardew needs the server and name typed in the game. Whether its mod can be
  handed them (a config file, a launch argument) has not been investigated; if it can, the recipe
  should do it and the step disappears. Other PC games will differ.
- **"Recommended" may not be a good first run for every game.** Archipelago's defaults are tuned
  by each game's maintainers, not for newcomers. Presets are per-game work this design allows but
  does not do.
- **Generation can fail or take minutes** for some titles and settings; the Play step must show
  progress and a readable failure.
- **Resuming a local room** depends on what the bundled server keeps on disk; the builder
  confirms before relying on it.
