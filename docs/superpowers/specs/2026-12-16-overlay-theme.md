# "Simple": a calm stream overlay theme

Status: approved by the owner 2026-12-15 (separate equal cards, one line each).

The owner (2026-12-15): "I'd like to make a new theme for the overlays that is meant to be simple
and nondistracting."

Mockups: `mockups/overlay-theme/simple.html` (open with `?bg=busy|dark`) and its renders,
`simple-cards-busy.png` and `simple-cards-dark.png`. Each shows all four widgets at their real
canvas size on a 1920x1080 frame: the stuck meter top left (with its other states stacked under
it), the map top right, the item cards bottom left (the dashed outline is the 440x420 cards
canvas), the recap bottom right (full, and with lines left out). The busy scene is bright on
purpose (snow and sand under the widgets, a yellow HUD, white water glints); the dark one is a dim
dungeon with torches. The scenes are random tiles drawn in the page, not a real game.

## The owner's answers to the first review

1. None of the first three directions as drawn: "The pills look bad because they are all different
   sizes." Every item card is the same size, aligned, whatever its text, with long text cut with an
   ellipsis. Keep the translucent surface, gold only for progression, coral only on the trap
   symbol, and fade-only motion. The stuck meter and the recap must not change width with their
   content either.
2. A new fourth theme; `plain` is not changed.
3. Name "Simple", id `simple`; component tests in `desktop/ui/tests/overlay-simple.test.ts`.
4. Cards have two lines: the item and who it is from or to, then the game and location, dim.
   Reversed by the owner on 2026-12-15: each card is one line (symbol, item, from or to the
   player); the game and location are not shown and stay in the card's accessible text.
5. Separate equal cards with a 6 px gap (the shared-panel variant was rejected). When the cards
   option is set above what fits, show only whole cards: the newest that fit, never one cut in
   half.

## Intent

A theme a streamer can leave on for hours without it competing with the game. The viewer looks at
the gameplay; the overlay is there when they glance at it, and asks for attention only when
something worth it happened (a progression item, a trap, being stuck).

## Goals

- Small and steady: compact type, and every widget a fixed size that does not change with its text.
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

The new theme keeps `plain`'s information model but strips its weight: uniform one-line cards
at 16 px instead of three lines at up to 22 px bold, one accent instead of four kind
colours, no stripes, a fade instead of a fly-in, no travelling dots or scaling pulses on the map, smaller type, and a
more transparent surface.

The owner chose a new theme over changing `plain`.

## Fit

Every card is 440x40 with a 6 px gap, so 9 whole cards fit the 440x420 canvas
(9 x 40 + 8 x 6 = 408). The default maximum is 3. The option goes up to 10; above 9 the theme
draws only the newest 9 (`cards.slice(-9)` inside the theme, no change to the shared queue).
Measured in the mockup's DOM: every card 440x40, every meter 380x56, both recaps 480 wide.

## The look in detail

Shared values, in the theme's own CSS:

| Token | Value | Use |
|---|---|---|
| surface | `rgb(16 18 22 / 0.78)` | every widget's backing |
| text | `#eceef1` | item names, values |
| dim | `#b9bec6` | who, labels, second lines |
| gold | `#f0d48a` | progression symbol and name, the map's latest line and progression voyages |
| coral | `#e9a097` | the trap symbol only |
| line | text at 45% | other voyages on the map |
| type | system-ui; 13, 15 and 16 px; weights 400 and 600 | |
| motion | opacity fade, 200 ms in and out, only when `motion` is true | |

Measured contrast (WCAG ratio, surface composited over the game behind it):

| Over | text | dim | gold | coral (symbol, needs 3:1) |
|---|---|---|---|---|
| white | 8.1 | 5.1 | 6.5 | 4.5 |
| HUD yellow `#ffeb3b` | 8.9 | 5.5 | 7.1 | 4.9 |
| black | 16.6 | 10.3 | 13.3 | 9.1 |

Per widget, with every state the other themes cover:

- **Cards.** Every card is 440x40 with a 10 px radius: the kind's `ItemSymbol` in a fixed 22 px
  column, then one 16 px line: "**item** from Mara" (received), "**item** to Alex" (sent) or
  "**item** found" (the streamer's own). The game and location are not drawn; they are in the
  card's accessible text. A long item name is cut with an ellipsis so "from <player>" stays
  whole. Progression: star and name in gold. Trap: coral triangle, name in the normal colour.
  Useful: grey gem. Filler: a small grey dot and a regular-weight name, same size card. Cards sit
  at the bottom of the canvas, oldest at the top; at most 9 (see Fit). With nine on screen a leaving
  card goes at once instead of fading, so no card is ever drawn cut by the canvas edge.
- **Map.** One translucent panel over the whole 640x400 canvas; players on a ring, the streamer at
  the bottom with a larger white dot, others with small grey dots; finished players get "✓" before
  the name and a faded dot; name over "game · 41% · sent 12" in small dim type, with a halo in the
  surface colour so lines never cut through text. A voyage is a 1.5 px straight line (gold for
  progression, grey otherwise) with the kind's `ItemSymbol` on it, nearer the receiver. The
  symbol is gold for progression, coral for a trap and light grey otherwise. Motion on:
  voyages fade in and out; motion off: they appear and disappear. No travelling dots. A pulse (the
  streamer found their own item) turns the streamer's dot ring gold for its duration, without
  scaling. "+N more" bottom right in dim type. The latest progression item is the one line at the
  top, in gold. Labels have a fixed width, centred on the node and cut with an ellipsis: 200 px for
  up to 6 players, 96 px up to 12 (the default). From 13 to 20 the others' labels are 56 px and show
  the name only; past 20 only the streamer is named and the others are dots. The streamer's label
  always has its game line (crowded, it sits a little lower to clear its neighbours).
- **Stuck.** Always 380x56, text vertically centred. Stuck: "Stuck for 4:12" (tabular figures)
  over "Waiting on **Hookshot** (Mara) · **Bow** (Alex)", dim, the locations left out so it stays
  one line. Moving: "12 checks in logic". Unknown: "112 of 273 checks done". Finished: "Goal
  reached". Hidden: nothing. Long text is cut with an ellipsis.
- **Recap.** Always 480 wide; a dim "Session recap" heading, then rows of fixed 26 px height with a
  150 px label column. A line with nothing to say is left out, so the card is shorter, not
  narrower; it sits at the bottom of its canvas. With every line empty it says "Nothing to report yet." under
  the heading, as Ribbons does. Fades in when `motion` is on.

## Files

- New: `desktop/ui/src/overlay/themes/simple/` with `Cards.svelte`, `Map.svelte`, `Stuck.svelte`,
  `Recap.svelte`, `index.ts`.
- `desktop/ui/src/overlay/themes/index.ts`: one import, one entry.
- `desktop/ui/screenshots/overlay-simple-{cards,map,stuck,recap}.png` (generated by the existing
  Playwright test, which picks up every theme folder).
- New: `desktop/ui/tests/overlay-simple.test.ts`, the theme's component tests, like the existing
  `tests/overlay-archipelago.test.ts` and `tests/overlay-ribbons.test.ts`. This file is outside the
  list the brief gave; it follows the pattern the other themes set.
- This spec and its mockups.

The overlay README has no theme list, so it needs no change.

## Tests and proof

- The existing `e2e/overlay.spec.ts` runs each widget in every theme folder, checks the page stays
  transparent, screenshots it with motion off and runs axe. It covers the new theme without
  change.
- Svelte component tests (`tests/overlay-simple.test.ts`) with fixed props for the states the fake
  feed does not reach: each card kind and role, the map with `more` and with no voyages, the stuck meter in every state, the
  recap with lines left out, and motion off giving no transition.
- `mise run test` with my own `E2E_PORT`, `mise run screenshots`, and I look at the four PNGs.
- A defect review of the diff by a separate agent.
