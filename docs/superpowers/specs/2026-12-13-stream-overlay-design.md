# Stream overlay: design

Date: 2026-12-13. Status: approved 2026-12-13.
Mockup (both themes, animated): `docs/superpowers/specs/mockups/stream-overlay-themes.html`
(copied from the brainstorm session's `overlay-directions-v2.html`).

## Intent

Archipelago streamers should be able to put Pallago's knowledge of the room on stream. Pallago
already tracks items, hints, chat and which checks are reachable; today that only shows in the app
window. The overlay shows it to viewers, inside OBS (the software streamers use to compose their
stream), as web pages that OBS loads through its Browser Source.

This is the first of three streaming projects. The next two (a Twitch connection with predictions;
chat-triggered actions in solo runs) will draw on the overlay, for example to show who redeemed
what. They are not part of this design, but the overlay must not make them harder.

Audience: Archipelago streamers in general, not one person. Setup must work without editing files.

Existing tools (ArchipelagoAlerts, Broadcast-Archipelago) already do standalone item alerts. What
they cannot do is use the tracker. The stuck meter, the recap and the themed map are the reasons to
build this inside Pallago.

## Goals

1. Four widgets, each its own page with a transparent background, placed separately in OBS:
   - **Item cards**: a card per item received or sent by the streamer's slot.
   - **Multiworld map**: every player as a node; every item sent in the room travels between nodes.
   - **Stuck meter**: how long the streamer has had no reachable checks, and what they wait for.
   - **Recap card**: a summary of the session.
2. Two themes in the first version, **Archipelago** and **Ribbons**, as in the mockup. A theme is
   only visuals. Adding a third later must need no change outside the overlay's page code.
3. The theme is chosen per widget, in the widget's URL, so themes can be mixed.
4. An **Overlay screen** in Pallago: turn the overlay on, copy each widget's URL, set its options,
   see a live preview, and press **Preview** to play fake events without being in a room.
5. A documented local feed, so streamers who code can build their own overlay page.

## Non-goals

- Twitch, YouTube or any chat-platform connection (next project).
- Loading third-party themes inside Pallago. Custom pages built against the feed are enough for now.
- Item artwork per game. Archipelago supplies none.
- A hosted service, accounts, or anything reachable from outside the streamer's computer.
- Sound.

## Anti-goals

- The overlay must never show something the streamer has not seen in Pallago: no spoilers. "Who
  holds my item" appears only when a hint has already revealed it.
- Turning the overlay on must not change the room for anyone: no extra connection, and nothing
  sent that other players can see or that alters the room. Reading the server's published data
  (as Pallago already does for hints) is allowed.
- Nothing listens on the network unless the streamer turned the overlay on.

## Approaches considered

- **A. Pallago serves the pages (chosen by the user).** A small web server inside Pallago, bound to
  `127.0.0.1`, serves the widget pages and a live feed. Gets everything Pallago knows; reuses the
  Svelte code. Cost: a local server in the app and a port.
- **B. A standalone page that joins the room itself.** Simple and works without Pallago, but has no
  tracker data, so no stuck meter and a thin recap. Rejected: it gives up the advantage.
- **C. A transparent window captured by OBS.** Rejected: window capture handles transparency badly
  on macOS and Windows.
- **D. A hosted web service.** Rejected: needs a server and accounts.

## How it works

### Pieces

1. **Overlay state** (`pallago-core`, pure and tested like `session.rs`): folds the packets the
   session already receives into what the widgets need: recent item events, the player list,
   stuck state, and session statistics.
2. **Overlay server** (`pallago-core`, behind a seam so tests bind `127.0.0.1:0`): serves the
   widget pages and the feed. Started and stopped by the Overlay screen's switch.
3. **Widget pages** (`desktop/ui`): a second page entry, built with the app. One route per widget;
   the theme is a set of Svelte components chosen by a URL parameter.
4. **Overlay screen** (`desktop/ui`, reached from Home): switch, URLs, options, preview.

### The server

- Binds `127.0.0.1` only, never `0.0.0.0`. Off by default; the on/off choice is saved in settings.
- Fixed default port **38291**, so OBS URLs survive a restart. Changeable on the Overlay screen. If
  the port is taken, the screen says so in plain words and the server stays off.
- Rejects requests whose `Host` header is not `127.0.0.1:<port>` or `localhost:<port>` (this stops
  a website from reaching it through a DNS trick). Sends no CORS headers, so web pages in a
  browser cannot read the feed. GET only.
- Routes: `/overlay/<widget>` (`cards`, `map`, `stuck`, `recap`), their static assets, and
  `/feed` (the live feed). Anything else is 404.
- Pages work when opened in a normal browser too; that is how the preview and the tests use them.

### The feed

- Server-sent events (a one-way stream over plain HTTP that browsers reconnect on their own) at
  `/feed`. On connect the server sends a `snapshot` with the full current state, then one event per
  change. A page that reconnects therefore never shows stale state.
- Every payload is JSON with a version field `v: 1`. Events:
  - `snapshot`: players, own slot, stuck state, statistics, recap visibility, whether connected.
  - `item`: sender, receiver, item name, item kind (progression, useful, filler, trap), location
    name, and whether the streamer's slot is the sender, the receiver, both or neither.
  - `players`: the player list changed (name, game, finished).
  - `stuck`: stuck state changed.
  - `stats`: statistics changed.
  - `recap`: show or hide.
- Fake events from **Preview** carry `preview: true` and never touch the statistics.
- The feed is documented in `docs/overlay-feed.md` with one example per event.

### Widget URLs and options

`http://127.0.0.1:38291/overlay/cards?theme=archipelago`. The Overlay screen builds the URL from
the options; the streamer never types parameters.

| Widget | Options (defaults) |
|---|---|
| all | `theme` = `archipelago` or `ribbons` (`archipelago`) |
| cards | show filler items (off), show items you send (on), seconds a card stays (6), most cards at once (3) |
| map | most players shown (12) |
| stuck | minutes before the meter appears (1) |
| recap | none |

Pages scale to the size of the OBS source. The Overlay screen shows a suggested size per widget.

### What each widget shows

**Item cards.** One card per `item` event that involves the streamer's slot. `item` events come
only from live `ItemSend` messages (which carry the item's flags and reach every player for every
item sent in the room). The replay of already-received items on connect or reconnect produces no
events, so no burst of old cards. Pallago's Chat screen already shows these same lines for all
players, so the map reveals nothing new. Progression items get
the theme's strongest treatment; traps get their own look; filler is small or hidden. Each card
shows the item, the other player, their game and the location. More events than fit wait in a
queue; if more than 10 wait, the oldest filler ones are dropped.

**Multiworld map.** A node per player: name, game, finished or not. The streamer's own node is
emphasised and shows their percentage of checks done. Each `item` event between two different
players animates along the line between them (found-your-own items pulse the node instead).
A label names the latest progression item sent.

- *Constraint found while writing this:* the Archipelago protocol does not tell a client how many
  checks other players have done. So other players' nodes show **no percentage**, unlike the
  mockup. They show finished or not (the server does publish that), and how many items they have
  sent this session.
- With more players than the limit, the map shows the streamer plus the most recently active
  others, and a "+N more" note.

**Stuck meter.** Uses the availability the tracker already computes (checks in logic).
- *Stuck* means: availability is ready, the slot has not finished, and no unchecked location is
  reachable. The meter appears after the configured delay and counts up.
- "Waiting on": the streamer's own unfound progression items that a hint has revealed, with who
  holds them. At most two. With no such hint it shows only the time. Archipelago's hint data
  carries the item's flags (`item_flags`); the session's hint type does not keep them yet and
  must. If a hint has no flags (an older server), treat the item as progression.
- Not stuck: a small "N checks in logic" counter.
- For games the tracker cannot compute availability for, the widget shows only checks done out of
  total, and never claims the streamer is stuck.

**Recap card.** Shown when the streamer presses **Show recap** on the Overlay screen, and
automatically when their slot reaches its goal. Hidden again by the same button.
- Statistics cover one *session*: from connecting to the room until disconnecting or pressing
  **Reset session**. Kept in memory only.
- Lines: checks at start and now; best gift (the most recent progression item received from
  another player); longest stuck stretch (omitted when availability is unknown); the player who
  sent the streamer the most items; how many items the streamer sent out.
- A line with nothing to say is left out rather than shown as zero.

### Themes

- A theme is a folder of Svelte components, one per widget, all taking the same props (the feed's
  data). A small registry maps the `theme` parameter to the folder. Unknown theme → the default.
- Item symbols: one shared set of four, by item kind, used by both themes.
- Both themes honour "reduce motion" (the OS setting, and a `motion=off` URL parameter): no
  travelling animation, events still appear. The screenshot tests use this.
- **Archipelago**: islands in a sea, boats for items (gold for progression), a lighthouse lit on a
  finished island, stamped parcels for cards, "becalmed" for stuck, a captain's log for the recap.
- **Ribbons**: dark glass panels edged with the logo's blue, orange and green; comets for items; a
  ring gauge for stuck; stat tiles for the recap.
- The mockup sets the look. Exact spacing, timing and drawing are the builder's.

### Overlay screen

- A switch: "Show the overlay to OBS". Under it, while on: the port, and for each widget a card
  with its theme picker, its options, the URL with a copy button, the suggested size, and a small
  live preview (the page itself in a frame).
- **Preview** plays a short scripted sequence of fake events through every open widget, including
  in OBS, so a streamer can position things without being in a room. It is one backend action
  that feeds the same `/feed`, and it is available only while the switch is on.
- Each widget's theme and options are saved in settings, so the URLs shown are the same after a
  restart.
- **Show recap / Hide recap**, and **Reset session**.
- A short "How to add this to OBS" note: add a Browser Source, paste the URL, set the size.

## Constraints

- Follow `AGENTS.md`: core stays UI-free and tested; tests bind `127.0.0.1` and write to temp dirs;
  fmt, clippy and `mise run test` stay clean; screenshots committed for each new screen state.
- The installed app is read-only at runtime; the server serves the pages from what the app already
  bundles, not from files it writes.
- Do not add a web framework for this. If a crate is used for HTTP, prefer one already in the
  dependency tree, and keep `Cargo.lock` changes to what the new crate needs.
- No new connection to the Archipelago room. The only new messages allowed are reads of the
  server's data storage (`Get` and `SetNotify`), used for other players' finished status
  (`_read_client_status_<team>_<slot>`), the same mechanism the hints already use.

## Decided by the user

- Build the overlay first of the streaming projects; Twitch only comes later.
- Pallago serves the pages itself (approach A).
- All four widgets.
- Both themes ship in the first version, and designs can be added later.

## Calls made while writing (not yet confirmed by the user)

- Other players show no percentage (protocol limit, above).
- Server-sent events for the feed, port 38291, off by default.
- The option list and defaults in the table.
- Large rooms: recent players plus "+N more", not a ring layout.
- The session is in memory only; the recap lines as listed.
- Other players' finished status is read from the server's data storage; this is the one new
  kind of message the overlay sends.
- Preview needs the switch on; widget themes and options are saved in settings.
- Saving the recap as an image is **left out** of the first version (it was floated in the
  conversation). It can follow once the recap's look is settled.

## Left to the builder

- How the HTTP server is written and how it gets the bundled page files (for example through
  Tauri's asset resolver, passed to core behind a seam).
- The shape of the overlay state's types, and where the reducer hooks into the session.
- How the pages are bundled as a second entry, and the component and file layout.
- The preview's fake sequence.
- Where the pages come from in development and tests (for example Vite for component and
  Playwright tests, with the Rust server tested for routing, headers and the feed).
- How the work is split into pull requests. A sensible order: feed and server with one plain
  widget; the Overlay screen; the Archipelago theme; the Ribbons theme.

## Checking it

- Core tests: the overlay state reducer (stuck timing with tokio's paused clock, statistics,
  preview events excluded), and the server (Host check, 404s, snapshot then events, port in use).
- Component tests per widget and theme with fixed feed data.
- Playwright states and committed screenshots: each widget in each theme, and the Overlay screen
  off, on and port-in-use, in light and dark.
- By hand, once, by a person with OBS: add each widget as a Browser Source on macOS and on
  Windows, confirm the background is transparent and the preview animates. Automated tests cannot
  cover this.
