# Overlay widget pages and themes

The four stream overlay widgets (item cards, multiworld map, stuck meter, recap card) are a second
page entry, `overlay.html`, served by Pallago's overlay server at `/overlay/<widget>?theme=…`. The
design is `docs/superpowers/specs/2026-12-13-stream-overlay-design.md`; the feed is
`docs/overlay-feed.md`.

## Adding a theme

A theme is visuals only. Add **one folder** and **one registry line**, and touch nothing else:

1. `themes/<id>/` with `Cards.svelte`, `Map.svelte`, `Stuck.svelte`, `Recap.svelte`, and an
   `index.ts` like `themes/plain/index.ts`: `export default { name, Cards, Map, Stuck, Recap } satisfies Theme`.
2. In `themes/index.ts`: `import <id> from "./<id>";` and `<id>,` in `themes`.

The Overlay screen's theme picker and the Playwright screenshots (`e2e/overlay.spec.ts`, one per
widget per theme folder) pick the new theme up on their own. Run `mise run screenshots` and commit
the theme's `overlay-<id>-*.png`.

## The contract

Each component receives only its props from `types.ts`, and never reads the feed:

| Component | Props |
|---|---|
| `Cards` | `cards: Card[]` (on screen now, oldest first), `motion` |
| `Map` | `nodes: MapNode[]` (the streamer first, then by slot), `more` ("+N more"), `voyages: Voyage[]` (items travelling now, both ends on the map), `latest` (latest progression item), `motion` |
| `Stuck` | `state: StuckState` (`hidden`, `unknown`, `moving`, `stuck` with `elapsed` and `waitingOn`, `finished`), `motion` |
| `Recap` | `visible`, then `checks`, `bestGift`, `longestStuck`, `topSender`, `sentOut`, each `null` when it has nothing to say (leave that line out), `motion` |

- **Canvas.** Each widget draws on a fixed canvas of its suggested size (`SIZES` in `options.ts`:
  cards 440×420, map 640×400, stuck 380×160, recap 480×400); `OverlayPage.svelte` scales it to the
  OBS source. Leave the background transparent: only the widget may paint.
- **Motion.** When `motion` is false (the OS's "reduce motion", or `motion=off` in the URL), show
  no travelling animation; events must still appear. The screenshots run with motion off.
- **Symbols.** Use `ItemSymbol.svelte` (`kind`, `size`; set its colour with CSS `color`) for the
  four item kinds, so every theme shares one set.
- **Timing is not yours.** How long cards stay, how many show, the overflow rule, how long a voyage
  or a pulse lasts, when the stuck meter appears and how it counts: all decided outside the theme.

## Shared logic (outside the themes)

| File | What it does |
|---|---|
| `feed.svelte.ts` | The feed connection (`/feed`, server-sent events) and the state it describes |
| `fakeFeed.ts` | A stand-in feed (`feed=fake`) for the browser, the tests and the Overlay screen's previews outside the app |
| `cards.ts` | Which item events become cards; the queue (at most `max`, each for `seconds`, oldest filler dropped past 10 waiting) |
| `map.ts` | Which players are on the map ("+N more"), voyages and pulses |
| `stuck.ts` | The stuck meter's state and counter, the recap's lines, `formatDuration` |
| `options.ts` | Each widget's options, their defaults, parsing, URLs and suggested sizes |
| `symbols.ts`, `ItemSymbol.svelte` | The four item-kind symbols |
| `motion.ts` | The motion on/off flag |
| `OverlayPage.svelte` | Runs the above for one widget and renders the theme's component |

## Trying it

- In a browser: `npm run dev`, then `http://127.0.0.1:5173/overlay.html?widget=map&theme=plain&feed=fake`.
  Add `&motion=off` to see the reduced-motion version.
- Against the app: `npm run build` first (in development Tauri serves the overlay pages from
  `dist/`), then `mise run app`, turn the overlay on, and open the URLs the Overlay screen shows.
