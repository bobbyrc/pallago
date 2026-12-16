# "Simple": a calm stream overlay theme

Status: design, revised after the owner's first review; waiting for approval to build.

The owner (2026-12-15): "I'd like to make a new theme for the overlays that is meant to be simple
and nondistracting."

Mockups: `mockups/overlay-theme/simple.html` (open with `?dir=cards|rows&bg=busy|dark`) and its
four renders, `simple-cards-busy.png`, `simple-cards-dark.png`, `simple-rows-busy.png`,
`simple-rows-dark.png`. Each shows all four widgets at their real canvas size on a 1920x1080
frame: the stuck meter top left (with its other states stacked under it), the map top right, the
item cards bottom left (the dashed outline is the 440x420 cards canvas), the recap bottom right
(full, and with lines left out). The busy scene is bright on purpose (snow and sand under the
widgets, a yellow HUD, white water glints); the dark one is a dim dungeon with torches. The scenes
are random tiles drawn in the page, not a real game.

## The owner's answers to the first review

1. None of the first three directions as drawn: "The pills look bad because they are all different
   sizes." Every item card is the same size, aligned, whatever its text, with long text cut with an
   ellipsis. Keep the translucent surface, gold only for progression, coral only on the trap
   symbol, and fade-only motion. The stuck meter and the recap must not change width with their
   content either.
2. A new fourth theme; `plain` is not changed.
3. Name "Simple", id `simple`; component tests in `desktop/ui/tests/overlay-simple.test.ts`.
4. Cards have two lines: the item and who it is from or to, then the game and location, dim.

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

The new theme keeps `plain`'s information model but strips its weight: uniform two-line cards
at 15 and 13 px instead of three lines at up to 22 px bold, one accent instead of four kind
colours, no stripes, a fade instead of a fly-in, no travelling dots or scaling pulses on the map, smaller type, and a
more transparent surface.

The owner chose a new theme over changing `plain`.

## Two variants of the uniform cards

### 1. Equal cards with a gap (recommended)

Each card is its own 440x52 translucent card, 6 px apart, newest at the bottom.

Why first: cards come and go one at a time, so each fades in and out on its own and nothing else
on screen changes size. The game shows through the gaps.

### 2. Equal rows in one panel

The same 440x52 rows, but in one shared panel with hairline dividers. Tidier as a block, but the
panel grows and shrinks by a row each time a card arrives or leaves, which is more movement at the
edge of the viewer's eye.

How many fit the 440x420 cards canvas: variant 1 fits 7 cards (52 px plus a 6 px gap each),
variant 2 fits 8 (52 px each). The default maximum is 3, so the default always fits. The option
goes up to 10, which fits neither this nor any other theme at its fixed size; past 7 (or 8) the
oldest cards are cut off at the top of the canvas. Measured in the mockup's DOM: every card is
440x52, every meter 380x56, both recaps 480 wide.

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
| type | system-ui; 13 and 15 px; weights 400 and 600 | |
| motion | opacity fade, 200 ms in and out, only when `motion` is true | |

Measured contrast (WCAG ratio, surface composited over the game behind it):

| Over | text | dim | gold | coral (symbol, needs 3:1) |
|---|---|---|---|---|
| white | 8.1 | 5.1 | 6.5 | 4.5 |
| HUD yellow `#ffeb3b` | 8.9 | 5.5 | 7.1 | 4.9 |
| black | 16.6 | 10.3 | 13.3 | 9.1 |

Per widget, with every state the other themes cover:

- **Cards.** Every card is 440x52 with a 10 px radius: the kind's `ItemSymbol` in a fixed 22 px
  column, then line 1 "**item** from Mara" (received), "**item** to Alex" (sent) or "**item** found"
  (the streamer's own), 15 px; line 2 "game · location", 13 px, dim; "game ·" is dropped when the
  game is unknown. Long text is cut with an ellipsis; the item name gives way first so "from
  <player>" stays whole. Progression: star and name in gold. Trap: coral triangle, name in the
  normal colour. Useful: grey gem. Filler: a small grey dot and a regular-weight name; same size
  card. Cards sit at the bottom of the canvas, oldest at the top.
- **Map.** One translucent panel over the whole 640x400 canvas; players on a ring, the streamer at
  the bottom with a larger white dot, others with small grey dots; finished players get "✓" before
  the name and a faded dot; name over "game · 41% · sent 12" in small dim type, with a halo in the
  surface colour so lines never cut through text. A voyage is a 1.5 px straight line (gold for
  progression, grey otherwise) with the kind's `ItemSymbol` on it, nearer the receiver. Motion on:
  voyages fade in and out; motion off: they appear and disappear. No travelling dots. A pulse (the
  streamer found their own item) turns the streamer's dot ring gold for its duration, without
  scaling. "+N more" bottom right in dim type. The latest progression item is the one line at the
  top, in gold.
- **Stuck.** Always 380x56, text vertically centred. Stuck: "Stuck for 4:12" (tabular figures)
  over "Waiting on **Hookshot** (Mara) · **Bow** (Alex)", dim, the locations left out so it stays
  one line. Moving: "12 checks in logic". Unknown: "112 of 273 checks done". Finished: "Goal
  reached". Hidden: nothing. Long text is cut with an ellipsis.
- **Recap.** Always 480 wide; a dim "Session recap" heading, then rows of fixed 26 px height with a
  150 px label column. A line with nothing to say is left out, so the card is shorter, not
  narrower; it sits at the bottom of its canvas. Fades in when `motion` is on.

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
