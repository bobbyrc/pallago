# A quiet stream overlay theme

Status: design, waiting for the owner's choice of direction.

The owner (2026-12-15): "I'd like to make a new theme for the overlays that is meant to be simple
and nondistracting."

Mockups: `mockups/overlay-theme/quiet.html` (open with `?dir=pills|line|panel&bg=busy|dark`) and
its six renders, `pills-busy.png`, `pills-dark.png`, `line-busy.png`, `line-dark.png`,
`panel-busy.png`, `panel-dark.png`. Each shows all four widgets at their real canvas size on a
1920×1080 frame: stuck meter top left, map top right, item cards bottom left, recap bottom right.
The busy scene is bright on purpose (snow and sand under the widgets, a yellow HUD, white water
glints); the dark one is a dim dungeon with torches. The scenes are random tiles drawn in the page,
not a real game.

## Intent

A theme a streamer can leave on for hours without it competing with the game. The viewer looks at
the gameplay; the overlay is there when they glance at it, and asks for attention only when
something worth it happened (a progression item, a trap, being stuck).

## Goals

- Small footprint: each widget uses less of its canvas than the other themes.
- Low contrast against the video, but readable at 1080p stream compression: text at least 4.5:1
  against its own surface even when the game behind it is white.
- Few colours: neutral greys, one accent (muted gold) for progression, and a muted coral only on
  the trap symbol.
- No motion beyond a fade, even with motion on. Motion off: nothing moves, things just appear.
- No decoration that carries no information: no borders, stripes, stamps, glows or shadows.
- Progression items weigh slightly more than the rest; filler weighs less.

## Non-goals

- Changing `plain` or any other theme, the shared overlay logic, the feed or the server.
- New widget options (font size, colours, opacity). The streamer scales the source in OBS.
- A light variant: overlays sit on video, and one dark translucent surface reads on both bright
  and dark games (contrast below).

## How it differs from `plain`

`plain` is the reference every theme copies from: complete and readable, but not quiet. Its cards
are full-width opaque panels, three lines each, 22 px bold item names and a coloured 5 px stripe in
one of four colours per kind; items fly in; the map is an opaque 640×400 panel with large filled
nodes, dashed coloured lines, dots travelling along them and nodes that scale-pulse; the stuck
meter has an orange stripe.

The new theme keeps `plain`'s information model but strips its weight: one-line pills sized to
their text instead of full-width panels, one accent instead of four kind colours, no stripes, a
fade instead of a fly-in, no travelling dots or scaling pulses on the map, smaller type, and a
more transparent surface.

Option considered: make `plain` quieter instead of adding a theme. Not recommended: `plain` is the
template themes are copied from and the large, high-contrast choice for streamers who want the
overlay to be noticed; turning it quiet removes that choice. A fourth theme is one folder and one
registry line.

## Directions

### A. Pills (recommended)

Each item card is a single-line pill sized to its content: kind symbol, item name, and "from Mara"
or "to Alex" in a dimmer, smaller type. Progression pills are a little larger with the star and the
name in muted gold; filler pills are smaller and lighter; a trap shows its triangle in muted coral
and the name in the normal text colour. The other widgets use the same translucent surface: a
two-line stuck meter, a small recap list, and a map with small dots, thin solid lines and a small
kind symbol on each line.

Why first: the best ratio of readability to footprint in the renders. Each pill backs only its
own text, so it reads over snow and sand as well as over the dungeon, and the empty canvas stays
empty.

### B. Line (text only)

No surfaces at all: text and symbols with a dark halo (text shadow) straight on the game. The
smallest footprint, but the renders show the cost: over the busy scene the text is busy too, and
the halo is the kind of fine detail stream compression smears first. Not recommended over bright,
detailed games; it suits dark games best.

### C. One panel

The item cards become rows of one shared panel (newest at the bottom, hairline dividers, the
player on the right); the other widgets as in A. Tidier as a block and easy to place in a corner,
but the panel is always as wide as the widget, so it covers more of the game than A when one
short item is showing.

## Proposed name

Name "Quiet", id `quiet`. It says what the theme is for in the theme picker. Alternative: "Muted"
(`muted`).

## The look in detail (direction A)

Shared values, in the theme's own CSS:

| Token | Value | Use |
|---|---|---|
| surface | `rgb(16 18 22 / 0.78)` | every widget's backing |
| text | `#eceef1` | item names, values |
| dim | `#b9bec6` | who, labels, secondary lines |
| gold | `#f0d48a` | progression symbol and name, the map's latest line and progression voyages |
| coral | `#e9a097` | the trap symbol only |
| line | text at 45% | other voyages on the map |
| type | system-ui; 13, 15, 17 px; weights 400 and 600 | |
| motion | opacity fade, 200 ms in and out, only when `motion` is true | |

Measured contrast (WCAG ratio, surface composited over the game behind it):

| Over | text | dim | gold | coral (symbol, needs 3:1) |
|---|---|---|---|---|
| white | 8.1 | 5.1 | 6.5 | 4.5 |
| HUD yellow `#ffeb3b` | 8.9 | 5.5 | 7.1 | 4.9 |
| black | 16.6 | 10.3 | 13.3 | 9.1 |

Per widget, with every state the other themes cover:

- **Cards.** Bottom-aligned column of pills, left-aligned, 6 px apart, oldest at the top. Each pill:
  `ItemSymbol` (18 px progression, 16 useful and trap, 12 filler), item name (ellipsis when too
  long), then "from <player>" (received), "to <player>" (sent) or "found" (the streamer's own item).
  The game and location are left out to keep each card to one line; the location stays in the
  accessible text. All four kinds and all three roles have a look.
- **Map.** One translucent panel over the canvas; players on a ring, the streamer at the bottom
  with a larger white dot, others with small grey dots; finished players get "✓" before the name
  and a faded dot; name above "game · 41% · sent 12" in small dim type, with a halo in the
  surface colour so lines never cut through text. A voyage is a 1.5 px straight line from sender to
  receiver (gold for progression, grey otherwise) with the kind's `ItemSymbol` on it, nearer the
  receiver. Motion on: the voyage fades in and out; motion off: it appears and disappears. No
  travelling dots. A pulse (the streamer found their own item) turns the streamer's dot ring gold
  for its duration, without scaling. "+N more" bottom right in dim type. The latest progression
  item is the one line at the top in gold.
- **Stuck.** One small panel. Stuck: "Stuck 4:12" (17 px, tabular figures) over one dim line
  "Waiting on **Hookshot** (Mara) · **Bow** (Alex)", the location left out to keep it to one line.
  Moving: "12 checks in logic". Unknown: "112 of 273 checks done". Finished: "Goal reached".
  Hidden: nothing.
- **Recap.** One panel: a dim "Session recap" heading, then label and value rows; a line with
  nothing to say is left out. Fades in when `motion` is on.

## Files

- New: `desktop/ui/src/overlay/themes/quiet/` with `Cards.svelte`, `Map.svelte`, `Stuck.svelte`,
  `Recap.svelte`, `index.ts`.
- `desktop/ui/src/overlay/themes/index.ts`: one import, one entry.
- `desktop/ui/screenshots/overlay-quiet-{cards,map,stuck,recap}.png` (generated by the existing
  Playwright test, which picks up every theme folder).
- New: `desktop/ui/tests/overlay-quiet.test.ts`, the theme's component tests, like the existing
  `tests/overlay-archipelago.test.ts` and `tests/overlay-ribbons.test.ts`. This file is outside the
  list the brief gave; it follows the pattern the other themes set.
- This spec and its mockups.

The overlay README has no theme list, so it needs no change.

## Tests and proof

- The existing `e2e/overlay.spec.ts` runs each widget in every theme folder, checks the page stays
  transparent, screenshots it with motion off and runs axe. It covers the new theme without
  change.
- Svelte component tests (`tests/overlay-quiet.test.ts`) with fixed props for the states the fake feed does not reach: each card
  kind and role, the map with `more` and with no voyages, the stuck meter in every state, the
  recap with lines left out, and motion off giving no transition.
- `mise run test` with my own `E2E_PORT`, `mise run screenshots`, and I look at the four PNGs.
- A defect review of the diff by a separate agent.
