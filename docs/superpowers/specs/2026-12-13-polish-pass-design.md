# Polish pass: colour, depth and motion across the app

Status: draft for approval, 2026-12-13.

The reference for the look and feel is the interactive mockup, in its fourth version:
`docs/superpowers/specs/mockups/polish-mockup.html` (the builder commits it from the coordinator's
scratch copy, with `mark.png` beside it). Where this document and the mockup disagree about how
something should look or move, the mockup wins. Where the mockup is silent, the rules here apply.

## Intent

Pallago is clean but still. The only animation in the app is the loading spinner; nothing reacts
to hover or press, screens swap instantly, and the moments players care about (an item arriving, a
location checked, the goal reached) only change some text. The logo is a blue, orange and green
swirl, and none of that colour appears in the interface.

The owner wants the app to look exceptional and feel alive: "lots more juice", with tasteful
animation where it makes sense. Shown a restrained first mockup, the owner asked for more; the
second, bolder mockup is the approved level.

## Goals

- Every screen uses one refreshed visual system: the current cream and brown base, the logo's
  colours as accents, soft depth, and gradients used on purpose.
- Everything a pointer can act on responds to hover, press and focus.
- Movement between screens and states is animated, never an instant swap.
- The three moments of play are celebrated: receiving a key item, checking a location, finishing
  the goal.
- Home is reworked as in the mockup, including a list of recent rooms.
- A player who turns on the system's "reduce motion" setting gets a complete, good-looking, still
  app.

## Non-goals

- New features, new screens, changed navigation or changed wording beyond what Home's rework
  needs. Behaviour stays as it is.
- The overlay widgets and their themes (`desktop/ui/src/overlay/**`). They have their own look.
- Sound.
- A user-facing settings page for motion. The system setting is the control.
- A new font. The system font and the rounded system font stay.

## Anti-goals

- Motion that delays the player: nothing may block input while it animates, and no transition a
  player waits through is longer than 350 ms.
- Motion that fights reading: text the player is reading never moves or pulses on its own.
- Lower contrast. Every text and control keeps at least the contrast it has today (4.5:1 for
  text); the accessibility checks in the browser tests stay green.
- A second visual system. Screens must not invent their own colours, shadows or timings.
- Jank on Linux, whose web view (WebKitGTK) is the slowest of the three.

## Constraints

- "Reduce motion" in the browser tests is the emulated system setting, as `screens.spec.ts` already
  sets it.
- Screens are Svelte 5 in `desktop/ui/src/screens/`, with shared parts in `desktop/ui/src/lib/`
  and tokens in `desktop/ui/src/app.css`. There is no animation library and no UI dependency
  beyond Tauri's.
- The browser tests take every screenshot with "reduce motion" on and animations disabled
  (`e2e/screens.spec.ts`), and 176 screenshots are committed. So the still version of each screen
  is what the screenshots show, and every one of them will change once.
- `mise run test` must stay green, including the accessibility (axe) checks and the keyboard spec.
- The app runs in three web views: WKWebView (macOS), WebView2 (Windows), WebKitGTK (Linux).
- Other work touches the screens too: PC game recipes just merged (`Recipe.svelte`, Library), and
  the Twitch connection will add a screen and a Home tile.

## Approaches

- **A. CSS and Svelte's built-in transitions, plus a small shared motion layer. Chosen (the
  designer's call; the owner left the how open).** Tokens for colour, depth, timing and easing in
  `app.css`; Svelte's `transition:`/`animate:` for elements entering, leaving and reordering; one
  small helper for particles. No new dependency, works in all three web views, and "reduce motion"
  is one media query plus one helper.
- **B. Add an animation library** (Motion, GSAP or Lottie). More power than this needs, a new
  dependency in a small app, and nothing in the mockup requires it; the mockup itself is plain CSS
  and about sixty lines of script.
- **C. A canvas effects layer** over the app for particles and backgrounds. Best-looking
  particles, but a second rendering path to keep in step with the layout, and costly on Linux.

## What the owner decided

- A refresh, not a redesign: keep the layout structure and the calm base, bring in the logo's
  colours and energy, add depth, rework Home, add motion throughout.
- The level of juice is the second mockup's ("I love the colors, animations").
- Home keeps that style and energy but not the mixed card sizes: its destinations are equal
  cards.
- The in-room screens must share Home's colour so the two do not look like different apps, but
  the region list itself stays calm: colour in the sidebar, header and activity only.

Everything else here is the designer's proposal.

## Design

### The visual system (in `app.css`)

- **Brand colours** as tokens, taken from the logo and the mockup: blue, cyan, orange, gold, green,
  lime, pink. Existing tokens (`--accent`, `--hint` and so on) keep their names and their jobs.
- **Where brand colour may appear:** icon chips, card washes and borders, progress fills, the
  selected item in the sidebar, the hero heading, celebration effects, and the drifting background
  colour. Not body text, and not form fields.
- **Each destination owns one colour pair,** used for its Home card, its icon chip and its own
  screen's header accent: Join blue and cyan, Host orange and gold, Player file green and lime,
  Library violet and blue, Stream overlay pink and orange. A later destination picks an unused
  pair.
- **Depth:** two shadow levels (resting, lifted) as tokens, in light and dark.
- **Timing:** three durations (fast 120 ms for press, base 220 ms for hover and small changes,
  slow 350 ms for screen changes and large moves) and two easings (a smooth ease-out, and a spring
  that overshoots slightly), as tokens. Screens use the tokens and never write their own numbers.

### Shared parts (in `lib/`)

Existing parts are upgraded in place so every screen benefits:

- `Tile` becomes the mockup's card: colour wash, lift and coloured shadow on hover, a tilt toward
  the pointer, a quick squeeze on press, the icon chip that tips and grows.
- `ProgressBar`: the flowing gradient fill, width changes that ease, and a shine when it grows.
- `Pill`: a small pop when its number changes.
- `Segmented`: the selection slides between options instead of jumping.
- `Spinner`: unchanged in behaviour, restyled to the brand colours.
- The accent button, plain button, field, card and checkbox styles in `app.css` get hover, press
  and focus states. The focus ring stays as visible as it is today.

New shared parts:

- A **motion helper** that answers "is motion allowed?" from the system setting, in the same way
  as the overlay's `motionAllowed`, so script-driven effects can be skipped.
- A **particles helper** (sparks, rings, confetti): DOM elements animated with transform and
  opacity only, removed when they finish, capped at 150 on screen at once, and never created when
  motion is off.
- A **celebration layer** mounted once in `App.svelte`, above every screen, where banners,
  flashes and particles are drawn. It never takes pointer events except the goal card's own
  dismiss.
- A **number that counts** to its new value.

### Motion rules

- **Screen changes:** the leaving screen fades, the arriving one fades in and slides a short
  distance; going back slides the other way.
- **Lists:** rows that appear, disappear or reorder do so with a short slide and fade (Svelte's
  `animate:flip` for reorders). A screen's first render staggers its main blocks as in the mockup.
  Long lists animate only the rows in view, and never more than the first twenty.
- **Opening and closing** (a tracker region, a details section): height eases; nothing snaps.
- **State changes** on a screen (connecting, failed, ready): the old content fades out as the new
  fades in; an error state gives one short shake to the control that failed, once.
- **Always-on motion** is limited to: the background colour drift, the Home drop zone (border,
  motes, the hopping chip), the logo's slow bob, the progress fill's flow, the connected dot's
  ping, and the sidebar game icon's glow. Nothing else moves by itself.
- **Performance:** animate only `transform` and `opacity`, plus gradient position on small
  elements. No `filter: blur` and no `backdrop-filter` on moving or large elements. Always-on
  animations pause when the window is hidden.

### The three moments

How the screens learn of them (designer's calls, made after the builder check; today's contract
does not carry enough):

- **Key item and goal come from the Rust core as a new "moment" event,** appended to the contract
  in a `// polish:` block. The core already tells a re-sent item from a new one (it de-duplicates
  received items by index) and sees a slot's status change, so it is the one place that can say
  "this just happened". The screens cannot: an activity entry has no item class and no marker for
  a replay. The key-item moment carries the item's name, its sender and its class; the goal moment
  carries the game, the slot and the stats. "Already celebrated" lives in the core, in memory.
- **A checked location is found by the Tracker comparing each snapshot with the one before.** The
  first snapshot after the Tracker opens, after a reconnect, or after the filter changes is a
  baseline and animates nothing. A row that the new snapshot drops from the current filter is kept
  on screen just long enough to play its exit.
- **Activity entries gain the item's class,** so a key item's entry can be highlighted.

- **Key item received** (an item classed as progression): the gold banner drops in from the top
  with the item's name and sender, rotating rays behind its icon, a brief gold flash, one ring and
  a burst of sparks; the activity entry arrives highlighted and fades to normal. Banners queue:
  one at a time, each shown about 2.5 seconds, and if more than three are waiting they collapse
  into one banner ("4 key items") so a release or a reconnect cannot flood the screen. Other items
  get only their animated activity entry.
- **Location checked:** on the Tracker, the checkbox fills and draws its tick, a small burst of
  sparks leaves it, the row strikes through and slides away, the count bumps, the region flashes
  once, the bars ease to their new width and the total bar shines. When many locations are
  checked in one update (more than five), only the counts and bars animate.
- **Goal finished:** the full-window celebration in the mockup: white flash, rings, a burst and a
  rain of confetti, and the card with the logo, the game and slot, and counted-up stats (checks,
  items sent, time played). The core already keeps these session figures for the overlay's recap
  card; the goal moment reuses them. A figure the core does not have is left out, not invented,
  and a card with only the check count is acceptable. It shows when the core sees the slot's status change to finished
  while connected. Opening or reconnecting to a room that was already finished shows nothing. Click, Escape or
  Enter dismisses it; focus moves to it and returns afterwards.

Items and checks that the server re-sends after a reconnect are not new and celebrate nothing.

### Home

As in the mockup: the logo with the hero heading and one line of help; the drop zone; one row of
equal cards, one per destination (Join a game, Host a game, Player file, Library, Stream overlay),
each with its icon chip, title and a description short enough for one line; then
"Recent rooms" when there are any (no heading and no placeholder when there are none, as today).
The list is fetched again each time Home is shown, so it is current after leaving a room.
The existing behaviours (dropping a
file, the not-a-patch-file message, opening a recent room) keep working unchanged. Each
entry declares its colour pair. All cards are the same size. A sixth card (Twitch) must fit: the
row becomes two rows of three, never a row with one orphan.

### The in-room screens

The Tracker, Items, Hints, Chat, Activity and the Sidebar carry the same colour as Home, as the
mockup's Tracker shows:

- **Sidebar:** a deep green-to-blue gradient with a slow drifting glow; each destination has a
  small coloured icon chip; the selected one has the sliding highlight.
- **Header card:** the screen's headline number sits in a card with the drop zone's treatment
  (colour washes, the slowly turning gradient border), with gradient heading text, the thick
  flowing bar, and the filter as a sliding segmented control.
- **The region list stays calm.** The owner found coloured region cards too busy for a screen
  watched for hours. Regions are flat rows separated by hairlines, with one bar colour (green to
  cyan), a quiet pill and a soft hover tint. No per-region colours, no chips, no always-on motion
  inside the list. The same holds for any long list on Items, Hints and Chat: colour lives in the
  frame around a list (sidebar, header card, activity), not in every row.
- **Activity entries** have a chip by kind: received in blue, sent in orange, key items in gold.
- Items, Hints and Chat follow the same pattern: a header card, calm rows, and the kind-of-item
  colours used consistently on small chips (key item gold, useful blue, trap pink, filler
  neutral).

### Every other screen

Each screen is brought onto the system, without changing what it does:

- cards and sections on the depth tokens, with the screen's colour pair on its header accent;
- every button, row and link with hover, press and focus states;
- its state changes, lists and disclosures following the motion rules;
- its progress and waiting states using the upgraded `ProgressBar` and `Spinner`;
- the faults the `ui-design-pass` checklist names fixed where found: unstyled native selects and
  sliders, text that wraps to three words a line, lopsided columns, clipped content.

Screens in scope: Home, Join, Host, Player file, Play, Library, Recipe, Community, Overlay (the
settings screen, not the widgets), Tracker, Items, Hints, Chat, Activity and the Sidebar.

### Reduce motion

With the system setting on:

- No movement: no slides, tilts, bobs, drifts, flows, particles, flashes or shakes.
- State is still shown: bars sit at their new width, the key-item banner appears and disappears
  without moving, the goal card appears with its final numbers, checked rows are simply checked.
- Colour, depth and hover and focus styling are unchanged, because they are not motion.

This still version is what every committed screenshot shows.

### Tests and proof

- All 176 screenshots are regenerated and each changed one is looked at, in light and dark.
- A test per moment: the banner shows the right item and sender; the queue collapses past three;
  re-sent items after a reconnect show nothing; the goal card shows once and is dismissable by
  keyboard; with motion off no particle element is ever created.
- The accessibility checks and the keyboard spec stay green, with the celebration layer mounted.
- A geometry check on Home and the Tracker at the default window size and at the window's minimum
  (860 by 560): no horizontal overflow, no wrapped card titles.
- Motion itself is checked by eye in a real browser, by capturing frames of each moment and each
  kind of transition, since the screenshots are still. The builder says which were checked.
- Linux: frame captures cannot prove smoothness. The builder runs the app's screens in WebKitGTK
  if a Linux machine is available, and otherwise says plainly that it was not checked.

## Order of work

1. **Foundation and Home** first, alone: tokens, shared parts, the celebration layer, the screen
   transition in `App.svelte`, and Home. It merges before anything else starts.
2. Then three streams in parallel, with separate files: **in the room** (Tracker, Sidebar, Items,
   Hints, Chat, Activity, and the three moments wired to real events), **getting started** (Join,
   Host, Player file, Play), and **library** (Library, Recipe, Community, Overlay settings).
3. The Twitch work starts after step 1 has merged, so its new screen is built on the new system
   instead of being restyled afterwards.

## Left to the builder

- Exact token values where the mockup's can be improved for contrast, as long as the look holds.
- How the screen transition is wired into `App.svelte`'s routing.
- Whether the tilt is a Svelte action or part of `Tile`.
- Each screen's small layout fixes, within "behaviour stays as it is".

## Not proven by this project

- Smoothness on Linux and Windows web views, unless the builder can run them.
- That the level of motion stays pleasant over a multi-hour session. The always-on list is short
  for that reason; it may need trimming after real use.
