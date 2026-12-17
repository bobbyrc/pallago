# Shared look and motion

The visual system for pallago's screens: tokens, colour pairs, shared parts, and the rules motion
follows. The design is `docs/superpowers/specs/2026-12-13-polish-pass-design.md`; the stream
overlay (`src/overlay/`) has its own themes and does not use any of this.

## Tokens (`src/app.css`)

| Token | Value | Use |
| --- | --- | --- |
| `--blue` `--cyan` `--orange` `--gold` `--green` `--lime` `--pink` `--violet` | brand hues | gradients, tiles, particles; never body text |
| `--shadow-rest`, `--shadow-lift` | light and dark sets | a card at rest, a card under the pointer |
| `--dur-fast` 120ms, `--dur-base` 220ms, `--dur-slow` 350ms | durations | presses, hovers, arrivals |
| `--ease-out`, `--ease-spring` | curves | settling, and the small overshoot on lifts and pops |
| `--button-hover` | accent mixed darker or lighter | accent button hover |
| `--drift` | 0.12 light, 0.22 dark | strength of the background blobs, capped so muted text keeps 4.5:1 |

The older surface, text, border and accent tokens are unchanged. Use the same names in TypeScript
through `motion.ts` (`FAST`, `BASE`, `SLOW`, `EASE_OUT`, `SPRING`).

## Colour pairs

Each destination has a two-colour pair. A class sets `--c` and `--c2`, and every part that takes a
pair (Tile, LiftCard, particles' callers) reads those.

| Class | Colours | Used by |
| --- | --- | --- |
| `pair-join` | blue, cyan | Join a game |
| `pair-host` | orange, gold | Host a game |
| `pair-player-file` | green, lime | Player file, the drop zone chip |
| `pair-library` | violet, blue | Library |
| `pair-overlay` | pink, orange | Stream overlay |
| `pair-twitch` | violet, pink | Twitch |

Free for the next destination: cyan with lime, gold with pink. Add a class next to
the others; do not reuse a pair, so each place keeps its own colour.

## Shared parts

- **LiftCard** (`LiftCard.svelte`): the Home card. `title`, `detail`, `icon`, `pair`, `onclick`. It
  tilts toward the pointer, lifts and casts a shadow in its own colour, and presses in.
- **Tile** (`Tile.svelte`): the gradient icon chip. Put an `Icon` inside it; give it a pair class
  on itself or a parent.
- **ProgressBar**: green-to-cyan fill that eases to its new width and shines once when it grows.
  `flow` turns on a slowly moving gradient; it is off by default.
- **SetupStage** (`SetupStage.svelte`): runfix-progress: a PC game's set-up stage line over its bar.
  `progress` is the core's `RecipeProgress` (or null), `fallback` the line while none has arrived. A
  measured stage shows its percent and a ProgressBar with `flow` on, so a stage that sits at one
  percent still moves; an unmeasured one (`total` 0) shows a spinner and a sweeping bar. Reduce
  motion stills both. `spinner={false}` drops the line's spinner where one already turns beside it,
  as on Starting, whose set-up step has its own. Used by the Recipe and Starting screens.
- **ConsoleMenu** (`ConsoleMenu.svelte`): community-library: the Library toolbar's console filter, a
  menu of radio items with counts. Keyboard as the Advanced menu: arrows, Home, End, Escape.
- **InstallConfirm** (`InstallConfirm.svelte`): community-library: the confirmation before a community
  game installs, shared by the Community screen and the Library. Nothing installs without it.
- **Pill**: pops once when its text changes, never on first render.
- **Segmented**: a thumb slides to the chosen option. It falls back to the plain selected style
  until it can measure, so it never flashes in the wrong place.
- **Spinner**: a cyan-green-lime ring. Under reduce motion it still turns, slowly, because it is the
  only sign that work is happening.
- **CountUp** (`CountUp.svelte`): a number that counts up to `value`. Screen readers only get the
  final value.
- **Celebration** (`Celebration.svelte`): mounted once in `App.svelte`. It listens for `moment`
  events and shows the key-item banner and the goal celebration. Screens never mount it.
- **motion.ts**: `motionAllowed()`, `ms(duration)` (0 when motion is off, so a transition is
  instant), `play`, `pop`, `shake`, and the `tilt` action.
- **particles.ts**: `burst`, `ring`, `rain`, `centre`. At most 150 particles exist at once, and
  none is created when motion is off.

## Motion checklist

Before adding motion, check each:

1. It answers something: a press landed, a screen changed, something arrived. Nothing loops
   except the few ambient pieces the design lists (drift, the drop zone border and motes, the
   banner rays, the spinner).
2. It uses the duration and curve tokens, not new numbers.
3. It animates `transform` and `opacity` only, so it stays on the compositor.
4. Durations go through `ms()` or the CSS tokens, so reduce motion makes them instant.
5. Particles go through `particles.ts`, never your own elements.
6. Nothing animates while the window is hidden: `App.svelte` adds `window-hidden`, which pauses CSS
   animations.
7. Focus and screen-reader text do not depend on an animation finishing.

## Moments

The core sends `{ kind: "moment", value }` events (`Moment` in `api.ts`):

- `keyItem`: another player sent you a progression item while you were connected. Items re-sent
  on reconnect never make one.
- `goal`: you reached your goal while connected. Opening or reconnecting to a finished room never
  makes one.

The banner shows one at a time for 2.5 s. When more than three are waiting, they collapse into one
banner ("4 key items", "From Jun, Sam and Mara"). The goal celebration is a dialog: it takes focus,
and Enter, Escape or a click closes it and returns focus.

### Triggering moments from the fake

- URL: `?screen=tracker&moment=keyItem`, `moment=keyItems` (five at once, to see the collapse) or
  `moment=goal`.
- Console: `pallagoFake.playMoment("keyItem" | "keyItems" | "goal")`, or
  `pallagoFake.moment({ kind: "keyItem", item: "Surf", from: "Mara", itemKind: "progression" })`.

`pallagoFake` exists only in fake mode (the browser dev server, never the Tauri app).

## Reduce motion

When the system asks for reduced motion:

- A global rule in `app.css` removes every CSS animation and transition except the spinner's slow
  turn.
- `ms()` returns 0, so Svelte transitions finish at once, and `play()` skips Web Animations.
- `particles.ts` creates no element at all; `moments.spec.ts` checks this with a mutation observer.
- `CountUp` shows the final number at once, and the tilt action does nothing.
- Everything else still happens: the banner still appears and the goal dialog still opens.

## Testing notes

- `tests/jsdom-motion.ts` stubs `matchMedia` and `Element.animate` for vitest; import it in a test
  file that mounts animated parts. `setReducedMotion(false)` turns motion on.
- Playwright uses port 5173 by default. Set `E2E_PORT` to run against a dev server on another port.
