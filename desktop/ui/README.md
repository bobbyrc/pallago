# Pallago screens (`desktop/ui`)

Every Pallago screen as a Svelte 5, TypeScript and Vite app. In a plain browser it runs against a
fake back end; inside the Tauri app (wave 2) it talks to the Rust side through the same contract,
`src/lib/api.ts`.

## Commands

```sh
npm ci                      # once
npm run dev                 # http://127.0.0.1:5173 against the fake
npm run check               # svelte-check and TypeScript
npm test                    # vitest: components, the routing rule, the fake
npx playwright install chromium   # once
npm run e2e                 # screenshots into screenshots/, axe checks, keyboard-only paths
```

## Layout

- `src/lib/api.ts`: the frozen contract. Byte-identical to the coordinator's copy.
- `src/lib/backend.ts`: the only place screens get a `Backend` and `Shell`. Outside Tauri it is
  the fake; inside Tauri it calls the snake_case commands and listens on the `pallago` event.
- `src/lib/fake/`: the fake back end and the sample Emerald session.
- `src/App.svelte`: the window, the title bar and the routing rule (`src/lib/routing.ts`).
- `src/screens/`: Home, Join, PlayerFile, Host, Play, and the tracker's Sidebar, Tracker and Activity.
- `src/app.css`: the Cartridge tokens as CSS custom properties, light and dark.

## URL parameters (fake only)

| Parameter | Values |
|---|---|
| `screen` | `home` (default), `join`, `playerFile`, `host`, `play`, `tracker`, `library` |
| `appearance` | `light`, `dark`; otherwise the system's `prefers-color-scheme` |
| `scenario` | see below |
| `delay` | ms per scripted step (default 400) |
| `hold` | a step that never finishes, to show a progress state: `lookUp`, `join`, `catalog`, `options`, `save`, `reading`, `creating`, `uploading`, `starting`, `open`, `core`, `rom`, `patch`, `retroArch`, `link`, `scan` |
| `os` | `macos`, `windows`, `linux`: overrides the OS for the host screen's firewall sentence |

Scenarios: `recent`, `notPatch` and `cancel` (Home and file pickers); `single` and `password`
(Join); `working`, `off`, `finished`, `reconnecting` and `quiet` (tracker); `catalogError`,
`optionsError`, `draft` and `saveError` (player file); `broken` and `hostFails` (host);
`ready`, `noServer`, `unsupported`, `openError`, `wrongRom`, `coreError`, `launch` and
`launchFails` (play); `libraryMixed`, `libraryPlay` and `libraryUnrecognised` (library).

The PC game recipe (`screen=recipe`, Stardew Valley) has five scenarios: `recipeNotFound`
(folder not found), `recipeReady` (set up, ready to play), `recipeMismatch` (the recipe doesn't match
this Pallago), `recipeLoaderTooOld` (the mod loader is too old); any other scenario is found but not
set up. `screen=library` with `recipeReady` also shows the PC GAMES section.

The Twitch predictions have 17 scenarios, all named `twitch…`: `twitchNotSetUp`, `twitchKeychain`,
`twitchDisconnected` (any other scenario is disconnected too), `twitchConnectFailed`, `twitchWaiting`, `twitchConnected`,
`twitchNotAffiliate`, `twitchNeedsReconnect`, `twitchSignedOut`, `twitchStarting`, `twitchBetting`,
`twitchCounting`, `twitchEnding`, `twitchWhoSends`, `twitchRecent`, `twitchBusy` and `twitchPaused`.
twitch-screen: open the Twitch screen with `screen=twitch`.

Join behaves by what is typed: a link whose room id contains `missing` is not found, a bare
`host:port` asks for a name, and any name other than Bridge or Mara is refused.

Example: `http://127.0.0.1:5173/?screen=tracker&appearance=dark&scenario=working`.
