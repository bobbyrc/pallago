// The one place screens get their `Backend` and `Shell`: the fake in a plain browser, Tauri inside the app.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { Backend, FileDrop, PallagoEvent, Shell } from "./api";
import { Fake } from "./fake/fake";

export interface Connection {
  backend: Backend;
  shell: Shell;
  /** Set only when running against the fake. */
  fake?: Fake;
}

export const inTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** URL parameters for the fake: `?screen=…&scenario=…&appearance=light|dark&delay=ms&hold=step&os=…`. */
export function params(search = typeof location === "undefined" ? "" : location.search) {
  const q = new URLSearchParams(search);
  return {
    screen: q.get("screen") ?? "home",
    scenario: q.get("scenario") ?? "",
    appearance: q.get("appearance"),
    delayMs: q.has("delay") ? Number(q.get("delay")) : undefined,
    hold: q.get("hold") ?? undefined,
    titleBar: q.get("titleBar") !== "off",   // titleBar=off: the browser tests of Windows and Linux, which have no pallago title bar
  };
}

export function connect(): Connection {
  if (inTauri()) return { backend: tauriBackend(), shell: tauriShell() };
  const p = params();
  const fake = new Fake({ scenario: p.scenario, delayMs: p.delayMs, hold: p.hold });
  return { backend: fake.backend, shell: fake.shell, fake };
}

// ---------- Tauri (wave 2: written to the frozen wiring, not yet run against a real Tauri app) ----------

const snake = (name: string) => name.replace(/[A-Z]/g, (c) => "_" + c.toLowerCase());

/** Each `Backend` method is a Tauri command of the same name in snake_case, with camelCase arguments. */
function tauriBackend(): Backend {
  const call = (name: string, args?: Record<string, unknown>) => invoke(snake(name), args).catch((e) => {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
  });
  const c = call as <T>(name: string, args?: Record<string, unknown>) => Promise<T>;
  return {
    session: () => c("session"),
    setTrackerFilter: (filter) => c("setTrackerFilter", { filter }),
    lookUpRoom: (input) => c("lookUpRoom", { input }),
    join: (target, name, password) => c("join", { target, name, password }),
    disconnect: () => c("disconnect"),
    recentRooms: () => c("recentRooms"),
    catalogGames: () => c("catalogGames"),
    gameOptions: (game) => c("gameOptions", { game }),
    playerNameProblem: (name) => c("playerNameProblem", { name }),
    playerFileDraft: (game) => c("playerFileDraft", { game }),
    playerFileName: (game, name) => c("playerFileName", { game, name }),
    playerFileYaml: (game, name, values) => c("playerFileYaml", { game, name, values }),
    savePlayerFile: (game, name, values, path) => c("savePlayerFile", { game, name, values, path }),
    host: () => c("host"),
    hostAdd: (paths) => c("hostAdd", { paths }),
    hostRemove: (id) => c("hostRemove", { id }),
    hostCreate: (route) => c("hostCreate", { route }),
    hostStop: () => c("hostStop"),
    hostReset: () => c("hostReset"),
    isPatchFile: (path) => c("isPatchFile", { path }),
    playOpen: (path) => c("playOpen", { path }),
    playChooseRetroarch: (path) => c("playChooseRetroarch", { path }),
    playInstallCore: () => c("playInstallCore"),
    playOpenRetroarch: () => c("playOpenRetroarch"),
    playRefresh: () => c("playRefresh"),
    playChooseRom: (path) => c("playChooseRom", { path }),
    playSetRoomAddress: (address) => c("playSetRoomAddress", { address }),
    playStart: () => c("playStart"),
    playStop: () => c("playStop"),
    // play:
    playSetPassword: (password) => c("playSetPassword", { password }),
    // chat:
    say: (text) => c("say", { text }),
    // library:
    library: () => c("library"),
    libraryAddFolder: (path) => c("libraryAddFolder", { path }),
    libraryRemoveFolder: (path) => c("libraryRemoveFolder", { path }),
    libraryRescan: () => c("libraryRescan"),
    // library-frontend:
    libraryArt: (game) => c("libraryArt", { game }),
    // community:
    community: () => c("community"),
    communityRetry: () => c("communityRetry"),
    communityInspectFile: (path) => c("communityInspectFile", { path }),
    communityInstallFile: (path, sha256) => c("communityInstallFile", { path, sha256 }),
    communityInstall: (id) => c("communityInstall", { id }),
    communityInstallChanged: (id, version, sha256) => c("communityInstallChanged", { id, version, sha256 }),
    communityRemove: (path) => c("communityRemove", { path }),
    communityShowAfterDark: (on) => c("communityShowAfterDark", { on }),
    communityShowNonGames: (on) => c("communityShowNonGames", { on }),
    isWorldFile: (path) => c("isWorldFile", { path }),
    // overlay:
    overlay: () => c("overlay"),
    overlaySet: (on, port) => c("overlaySet", { on, port }),
    overlaySetWidget: (widget, settings) => c("overlaySetWidget", { widget, settings }),
    overlayPreview: () => c("overlayPreview"),
    overlayShowRecap: (show) => c("overlayShowRecap", { show }),
    overlayResetSession: () => c("overlayResetSession"),
    // recipes:
    recipes: () => c("recipes"),
    recipeOpen: (id) => c("recipeOpen", { id }),
    recipeChooseFolder: (id, path) => c("recipeChooseFolder", { id, path }),
    recipePrepare: (id) => c("recipePrepare", { id }),
    recipeInstall: (id) => c("recipeInstall", { id }),
    recipeRemove: (id) => c("recipeRemove", { id }),
    recipePlay: (id, address, slot, password) => c("recipePlay", { id, address, slot, password }),
    recipeDeleteLeftovers: (id) => c("recipeDeleteLeftovers", { id }),
    recipeKeepLeftovers: (id) => c("recipeKeepLeftovers", { id }),
    // twitch:
    twitch: () => c("twitch"),
    twitchConnect: () => c("twitchConnect"),
    twitchCancelConnect: () => c("twitchCancelConnect"),
    twitchDisconnect: () => c("twitchDisconnect"),
    twitchStart: (question) => c("twitchStart", { question }),
    twitchCancel: () => c("twitchCancel"),
    twitchSetAuto: (question, on) => c("twitchSetAuto", { question, on }),
    twitchSetSettings: (settings) => c("twitchSetSettings", { settings }),
    twitchPause: (paused) => c("twitchPause", { paused }),
    // flows:
    games: () => c("games"),
    runsSort: () => c("runsSort"),
    setRunsSort: (sort) => c("setRunsSort", { sort }),
    gameNew: (game, recipe, name, values, title) => c("gameNew", { game, recipe, name, values, title }),
    gameStart: (id) => c("gameStart", { id }),
    gameAnswer: (yes) => c("gameAnswer", { yes }),
    gameCancel: () => c("gameCancel"),
    gameForget: (id) => c("gameForget", { id }),
    gameStartView: () => c("gameStartView"),
    gameSaveSettings: (id, path) => c("gameSaveSettings", { id, path }),
    // runfix-flow:
    gameLaunch: (id) => c("gameLaunch", { id }),
    // invited:
    inviteLookUp: (input) => c("inviteLookUp", { input }),
    gameJoin: (target, name, game, title) => c("gameJoin", { target, name, game, title }),
    gameJoinFile: (path, title) => c("gameJoinFile", { path, title }),
    // finished-rom:
    siteFiles: (game, paths) => c("siteFiles", { game, paths }),
    gameNewFromSite: (game, rom, settings, friends, title) => c("gameNewFromSite", { game, rom, settings, friends, title }),
    gameRename: (id, title) => c("gameRename", { id, title }),
    gameSetPassword: (id, password) => c("gameSetPassword", { id, password }),
    gameAddFile: (id, path) => c("gameAddFile", { id, path }),
    // friends:
    friendsNew: (game, recipe, name, values, title) => c("friendsNew", { game, recipe, name, values, title }),
    friendsAdd: (id, path) => c("friendsAdd", { id, path }),
    friendsRemove: (id, name) => c("friendsRemove", { id, name }),
    friendsStart: (id, website) => c("friendsStart", { id, website }),
    onEvent(handler) {
      // Every event arrives on one Tauri event, `pallago`, with the serialized `{kind, value}` as payload.
      const stop = listen<PallagoEvent>("pallago", (e) => handler(e.payload));
      return () => void stop.then((unlisten) => unlisten());
    },
  };
}

/** Tauri's dialog and opener plugins, called through `invoke` so no plugin packages are needed. */
function tauriShell(): Shell {
  const paths = (picked: unknown): string[] | null =>
    picked == null ? null : (Array.isArray(picked) ? picked : [picked]).map(String);
  return {
    async pickFiles(title, extensions, multiple) {
      const filters = extensions.length ? [{ name: title, extensions }] : [];
      return paths(await invoke("plugin:dialog|open", { options: { title, filters, multiple, directory: false } }));
    },
    async pickSavePath(title, suggestedName) {
      // flows: issue #34, the dialog starts in Documents, not the folder last used.
      const defaultPath = await invoke<string>("default_save_path", { name: suggestedName }).catch(() => suggestedName);
      const picked = await invoke<string | null>("plugin:dialog|save", { options: { title, defaultPath } });
      return picked ?? null;
    },
    async openLink(url) {
      if (!/^https?:\/\//i.test(url)) throw new Error("Only web links can be opened.");
      await invoke("plugin:opener|open_url", { url });
    },
    onOpenFiles(handler) {
      // Listen first, then take the files queued before the screens were ready, so none is missed.
      const stop = listen<string[]>("open-files", (e) => handler(e.payload));
      void stop.then(() => invoke<string[]>("open_files_ready")).then((paths) => {
        if (paths.length) handler(paths);
      });
      return () => void stop.then((unlisten) => unlisten());
    },
    copyText: (text) => writeText(text),
    setWindowTitle: (title) => getCurrentWindow().setTitle(title),
    showInFolder: (path) => revealItemInDir(path),
    onWindowFocus(handler) {
      const stop = getCurrentWindow().onFocusChanged(({ payload }) => { if (payload) handler(); });
      return () => void stop.then((unlisten) => unlisten());
    },
    onFileDrop(handler) {
      const stop = getCurrentWebview().onDragDropEvent(({ payload }) => {
        // "over" carries no paths; "leave" means the drag went away without a drop.
        const drop: FileDrop =
          payload.type === "drop" ? { kind: "drop", paths: payload.paths }
            : payload.type === "enter" ? { kind: "hover", paths: payload.paths }
              : payload.type === "over" ? { kind: "hover", paths: [] }
                : { kind: "cancel" };
        handler(drop);
      });
      return () => void stop.then((unlisten) => unlisten());
    },
    // library:
    async pickFolder(title) {
      return paths(await invoke("plugin:dialog|open", { options: { title, multiple: false, directory: true } }))?.[0] ?? null;
    },
  };
}
