// A fake Rust side for wave 1: it implements `Backend` and `Shell` with scripted flows, so every
// screen and state can be seen in a plain browser. `scenario` picks the script; see README.md.
import type {
  Backend, ChecklistItem, FileDrop, Friend, GameOption, HostPlayer, HostRoute, HostView, JsonValue, LaunchStepView,
  LibraryFile, LibraryGame, LibraryView, OptionsLayout, PallagoEvent, PatchInfo, PlayerFileDraft, PlayView, RecentRoom, RoomLookup,
  SessionView, Shell, TrackerFilter,
  // community:
  ChangedWorld, CommunityView, InstalledWorld, ListedWorld,
  // overlay:
  OverlayView,
  // recipes:
  RecipeProgress, RecipeRemoval, RecipeRow, RecipeView,
  // library-frontend:
  Cover, CoverSource, Platform,
  // polish:
  Moment,
  // twitch:
  OpenPredictionView, PredictionPhase, PredictionSettings, RecentPredictionView, TwitchAccount, TwitchQuestion,
  TwitchQuestionView, TwitchView,
  // polish-room:
  ItemKind,
  // flows:
  RunsSort, SavedGame, StartAsk, StartFix, StartStep, StartStepView, StartView, StepState,
  // finished-rom:
  SiteFiles, SiteStep,
} from "../api";
import { FAKE_OVERLAY_CHANNEL } from "../../overlay/fakeFeed";
import { emeraldActivity, emeraldChat, emeraldHints, emeraldItems, emeraldRegions, filterRegions } from "./sample";

export interface FakeConfig {
  scenario?: string;
  /** How long each scripted step takes, in ms. A huge value freezes a flow mid-way for screenshots. */
  delayMs?: number;
  /** A step that never finishes, to screenshot it: lookUp, join, reading, creating, uploading, starting, link, catalog, options, save, shuffle, room, setUp, launch. */
  hold?: string;
  now?: () => number;
}

const idleSession = (): SessionView => ({
  status: { kind: "idle" }, room: "", game: "", slotName: "", doneCount: 0, totalCount: 0, finished: false,
  availability: { kind: "off", note: "" }, filter: "left", regions: [], activity: [],
  chat: [], hints: [], items: [],
});

const NOT_A_LINK =
  "That doesn't look like a room link. It should look like https://archipelago.gg/room/… or archipelago.gg:38281.";

export class Fake {
  readonly backend: Backend;
  readonly shell: Shell;
  private handlers = new Set<(e: PallagoEvent) => void>();
  private openHandlers = new Set<(paths: string[]) => void>();
  private dropHandlers = new Set<(drop: FileDrop) => void>();
  private focusHandlers = new Set<() => void>();
  private session = idleSession();
  private sessionFilter: TrackerFilter = "available";
  private hostView: HostView = { players: [], problems: [], phase: { kind: "collecting" }, busy: false };
  private playView: PlayView | null = null;
  private roomAddress = "";
  // The saved run the tracker is connected to, and its room: the run is live while the session is in that room.
  private tracking: { id: string; room: string } | null = null;
  // library:
  private libraryView: LibraryView;
  // community:
  private communityView: CommunityView;
  // community-library: the whole community list, before 18+ games are filtered out.
  private listing: ListedWorld[];
  // overlay:
  private overlayView: OverlayView;
  // recipes:
  private recipeView: RecipeView;
  // The remembered ROM game whose patch pallago launched into RetroArch, until RetroArch closes.
  private playingRun: string | null = null;
  // twitch:
  private twitchView: TwitchView;
  // flows:
  private savedGames: SavedGame[];
  private runsSort: RunsSort = "recent";
  private gameCount: number;
  private startView: StartView | null = null;
  /** Counts starts; a script whose number is no longer the current one stops. */
  private startRun = 0;
  private startAnswer: ((yes: boolean) => void) | null = null;
  /** Scenario steps that happen only the first time, by name. */
  private spent = new Set<string>();
  // invited: joined games whose friend's file pallago keeps, and the passwords given.
  private friendFiles = new Set<string>();
  // finished-rom: the games whose ROM came from the two files the website gave, by id.
  private siteRoms = new Set<string>();
  private passwords = new Map<string, string>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  readonly scenario: string;
  private delayMs: number;
  private hold: string;
  private now: () => number;
  /** Everything the screens asked for, for tests. */
  readonly calls: { method: string; args: unknown[] }[] = [];
  readonly opened: string[] = [];

  constructor(config: FakeConfig = {}) {
    this.scenario = config.scenario ?? "";
    this.delayMs = config.delayMs ?? 400;
    this.hold = config.hold ?? "";
    this.now = config.now ?? Date.now;
    this.libraryView = initialLibrary(this.scenario);
    // flows: the checklist start needs Pokemon Emerald playable, with its ROM found.
    if (this.scenario === "startChecklist") Object.assign(this.libraryView.games.find((g) => g.name === "Pokemon Emerald")!, { playReady: true, rom: { path: "/home/player/ROMs/GBA/Pokemon - Emerald Version (USA, Europe).gba", entry: null, note: null } });
    // rom-onboarding: the ROM set-up scenarios pick Pokemon Emerald the same way; its ROM is found.
    if (["romNoRetroArch", "romDownloadFails", "romPatch"].includes(this.scenario)) Object.assign(this.libraryView.games.find((g) => g.name === "Pokemon Emerald")!, { playReady: true, rom: { path: "/home/player/ROMs/GBA/Pokemon - Emerald Version (USA, Europe).gba", entry: null, note: null } });
    // snes-sni: the SNI scenarios pick Super Metroid, playable with its ROM found, the same way.
    if (SNI_SCENARIOS.includes(this.scenario)) Object.assign(this.libraryView.games.find((g) => g.name === "Super Metroid")!, { playSupported: true, playReady: true, rom: { path: "/home/player/ROMs/SNES/Super Metroid (Japan, USA) (En,Ja).smc", entry: null, note: null } });
    this.communityView = initialCommunity(this.scenario);
    this.listing = listingFor(this.scenario);
    // community-library: Archipelago loads installed community games with the rest, so the helper lists them too.
    for (const w of this.communityView.installed) {
      if (this.scenario.startsWith("library") && !this.libraryView.games.some((g) => g.name === w.game)) {
        this.libraryView.games.push({ name: w.game, title: w.game, description: "", checkable: false, rom: null, playReady: false, patch: null, patchFileEndings: [], playSupported: false, platform: "other", parts: [], finishedRom: null });
      }
    }
    this.overlayView = initialOverlay(this.scenario);
    this.recipeView = initialRecipe(this.scenario);
    // polish-library: `longNames`, the longest names the library screens show, for their geometry check.
    if (this.scenario === "longNames") {
      this.libraryView = initialLibrary("libraryPlay");
      this.libraryView.folders.push("/Users/player/Library/Mobile Documents/com~apple~CloudDocs/Emulation/Game Boy Advance/No-Intro Collection 2026");
      this.libraryView.games.find((g) => g.playReady)!.patch = "/home/player/Downloads/AP_38281907412345678_P12_BridgeWithAVeryLongPlayerName.apemerald";
      this.communityView = initialCommunity("communityUpdate");
      this.communityView.installed.push({ ...world("Ship of Harkinian: The Legend of Zelda Ocarina of Time", "10.2.0-beta.4"),
        repo: "HarbourMasters/Archipelago-ShipOfHarkinian-Integration" });
    }
    this.twitchView = initialTwitch(this.scenario);
    // flows:
    this.savedGames = initialGames(this.scenario, this.now());
    // runs: runsAll shows Sleepy Lantern starting, so Runs puts it at the top with its Open button.
    if (this.scenario === "runsAll") this.startView = freshStart(this.savedGames.find((g) => g.title === "Sleepy Lantern")!);
    this.gameCount = this.savedGames.length;
    this.backend = this.makeBackend();
    this.shell = this.makeShell();
    // runs: a live connection the Runs and Games pages show. runsUnsaved is connected to a game that is not remembered.
    if (this.scenario === "runsPlaying") this.recipeView = { ...this.recipeView, running: true };
    if (this.scenario === "runsLive" || this.scenario === "runsReconnecting" || this.scenario === "runsPlaying" || this.scenario === "runsBig") this.trackRun("r1", "Stardew Valley", "Robin", "127.0.0.1:38281");
    if (this.scenario === "runsUnsaved") this.connect("Pokemon Emerald", "Bridge");
    if (this.scenario === "runsLiveLong") { const l1 = this.savedGames.find((g) => g.id === "l1")!; this.trackRun("l1", l1.game, l1.name, "archipelago.gg:38281"); }
  }

  /** Puts the session in a room, as the tracker scenarios start. */
  connect(game = "Pokemon Emerald", slotName = "Bridge", room = "archipelago.gg:38281") {
    const s = this.scenario;
    // As the core does for a new connection while in a room.
    if (this.inRoomNow()) this.setStatus({ kind: "connecting" });
    const regions = emeraldRegions({ finished: s === "finished" });
    const availability: SessionView["availability"] =
      s === "working" ? { kind: "working" }
        : s === "off" ? { kind: "off", note: "pallago can't tell what's available in this game yet." }
          : s === "finished" ? { kind: "off", note: "" }
            : { kind: "ready" };
    this.sessionFilter = availability.kind === "ready" ? "available" : "left";
    const doneCount = regions.reduce((n, r) => n + r.done, 0);
    const totalCount = regions.reduce((n, r) => n + r.total, 0);
    this.session = {
      status: s === "reconnecting" || s === "runsReconnecting" ? { kind: "reconnecting" } : { kind: "connected" },
      room, game, slotName, doneCount, totalCount, finished: doneCount === totalCount,
      availability, filter: this.sessionFilter,
      regions: [], activity: s === "quiet" ? [] : emeraldActivity(this.now()),
      chat: s === "quiet" ? [] : emeraldChat(this.now()),
      hints: s === "quiet" ? [] : emeraldHints(),
      items: s === "quiet" ? [] : emeraldItems(),
    };
    // Checks are available only once availability is ready, as the core sends them.
    this.allRegions = availability.kind === "ready" ? regions
      : regions.map((r) => ({ ...r, available: 0, checks: r.checks.map((c) => ({ ...c, available: false })) }));
    // polish-room: `scenario=long` gives every name the room shows its longest form, for the geometry checks.
    if (s === "long") this.lengthen();
    this.refilter();
  }

  // polish-room:
  /** The longest names a room shows: Archipelago caps player names at 16 characters; games, regions,
   * locations and items have no cap, so these are long real-world shapes. */
  private lengthen() {
    const LONG = "Yu-Gi-Oh! Ultimate Masters: World Championship Tournament 2006";
    this.session = {
      ...this.session, game: LONG, slotName: "Bridgewater_1234",
      activity: this.session.activity.map((a) => ({ ...a, item: `${a.item} of the Ancient Hero (Progressive)`, otherPlayer: "Marabelle_Sunday" })),
      items: this.session.items.map((i) => ({ ...i, name: `${i.name} of the Ancient Hero (Progressive)`, senders: ["Marabelle_Sunday", "Junebug_Wildcat", "Server"] })),
      hints: this.session.hints.map((h) => ({ ...h, item: `${h.item} of the Ancient Hero`, location: "Ganon's Tower - Big Key Room - Left Chest", receiver: "Marabelle_Sunday", entrance: h.entrance && "Death Mountain Return Cave (West)" })),
      chat: this.session.chat.map((m) => ({ ...m, parts: m.parts.map((p) => (p.kind === "player" ? { ...p, text: "Marabelle_Sunday" } : p)) })),
    };
    this.allRegions = this.allRegions.map((r, n) => ({
      ...r, name: n % 2 ? `${r.name} - Hidden Grotto Beneath the Waterfall` : r.name,
      checks: r.checks.map((c) => ({ ...c, name: `${c.name} - Sealed Chest Behind the Cracked Wall (Upper Ledge)` })),
    }));
  }

  // polish-room:
  /** Checks `count` reachable locations, as the core reports them: counts, regions and the filter update. */
  checkLocations(count = 1) {
    let left = count;
    this.allRegions = this.allRegions.map((r) => {
      const checks = r.checks.map((c) => (left > 0 && c.available ? (left--, { ...c, done: true, available: false }) : c));
      return { ...r, checks, done: checks.filter((c) => c.done).length, available: checks.filter((c) => c.available).length };
    });
    const doneCount = this.allRegions.reduce((n, r) => n + r.done, 0);
    this.session = { ...this.session, doneCount, finished: doneCount === this.session.totalCount };
    this.refilter();
  }

  // polish-room:
  /** Another player sends an item: it joins the activity and the items; a progression item also plays its moment. */
  receiveItem(item = "Surf", from = "Mara", itemKind: ItemKind = "progression") {
    const s = this.session;
    const id = Math.max(0, ...s.activity.map((a) => a.id)) + 1;
    const activity = [{ id, kind: "received" as const, item, otherPlayer: from, atMs: this.now(), itemKind }, ...s.activity].slice(0, 200);
    const had = s.items.find((i) => i.name === item);
    const items = had
      ? s.items.map((i) => (i === had ? { ...i, count: i.count + 1, senders: i.senders.includes(from) ? i.senders : [...i.senders, from] } : i))
      : [...s.items, { name: item, kind: itemKind, count: 1, senders: [from] }];
    this.session = { ...s, activity, items };
    this.emit({ kind: "session", value: this.session });
    if (itemKind === "progression") this.moment({ kind: "keyItem", item, from, itemKind });
  }

  private allRegions = emeraldRegions();

  private refilter() {
    this.session = { ...this.session, filter: this.sessionFilter, regions: filterRegions(this.allRegions, this.sessionFilter) };
    this.emit({ kind: "session", value: this.session });
  }

  // polish:
  /** Plays a moment, as the core sends one. */
  moment(value: Moment) {
    this.emit({ kind: "moment", value });
  }

  // polish:
  /** A sample moment by name, for `?moment=` and the tests: keyItem, keyItems (five at once), or goal. */
  playMoment(name: string) {
    const keys: [string, string][] = [["Surf", "Mara"], ["Mach Bike", "Jun"], ["Devon Scope", "Sam"], ["Hookshot", "Mara"], ["Lamp", "Jun"]];
    const key = ([item, from]: [string, string]) => this.moment({ kind: "keyItem", item, from, itemKind: "progression" });
    if (name === "keyItem") key(keys[0]);
    else if (name === "keyItems") keys.forEach(key);
    else if (name === "goal") {
      const s = this.session;
      this.moment({ kind: "goal", game: s.game || "Pokemon Emerald", slotName: s.slotName || "Bridge",
        checks: s.totalCount || 194, total: s.totalCount || 194, itemsSent: 87 });
    }
  }

  private inRoomNow(): boolean {
    return this.session.status.kind === "connected" || this.session.status.kind === "reconnecting";
  }

  /** A saved run is live when the session is in its room as its player, and it is the run being tracked. */
  private isLive(g: SavedGame): boolean {
    return this.tracking?.id === g.id && this.inRoomNow() && this.session.room === this.tracking.room && this.session.slotName === g.name;
  }

  /** Connects to a saved run's room, unless the session is already there as that player. */
  private trackRun(id: string, title: string, player: string, room: string) {
    if (this.inRoomNow() && this.session.room === room && this.session.slotName === player) return;
    this.tracking = { id, room };
    this.connect(title, player, room);
  }

  /** "Disconnect" without stopping the timers: the session goes idle, as the tracker shows after a leave. */
  private hangUp() {
    this.session = idleSession();
    this.emit({ kind: "session", value: this.session });
  }

  /** Stops every pending scripted step. */
  dispose() {
    for (const t of this.timers) clearTimeout(t);
    this.timers.clear();
  }

  private emit(event: PallagoEvent) {
    for (const h of this.handlers) h(structuredClone(event));
  }

  private later(steps: number, then: () => void) {
    const t = setTimeout(() => { this.timers.delete(t); then(); }, this.delayMs * steps);
    this.timers.add(t);
  }

  private wait(steps: number, step: string) {
    return new Promise<void>((resolve) => { if (step !== this.hold) this.later(steps, resolve); });
  }

  private setStatus(status: SessionView["status"]) {
    this.session = { ...this.session, status };
    this.emit({ kind: "session", value: this.session });
  }

  private setHost(patch: Partial<HostView>) {
    this.hostView = { ...this.hostView, ...patch };
    this.emit({ kind: "host", value: this.hostView });
  }

  private setPlay(patch: Partial<PlayView>) {
    if (!this.playView) return;
    this.playView = { ...this.playView, ...patch };
    this.playView.canPlay = this.playView.checklist.every((i) => i.done);
    this.emit({ kind: "play", value: this.playView });
  }

  private record(method: string, args: unknown[]) {
    this.calls.push({ method, args });
  }

  private makeBackend(): Backend {
    const fake = this;
    const s = this.scenario;
    return {
      async session() { return structuredClone(fake.session); },
      async setTrackerFilter(filter) {
        fake.record("setTrackerFilter", [filter]);
        fake.sessionFilter = filter;
        fake.refilter();
      },

      async lookUpRoom(input) {
        fake.record("lookUpRoom", [input]);
        let text = input.trim();
        if (text.toLowerCase().startsWith("/connect ")) text = text.slice(9).trim();
        await fake.wait(1, "lookUp");
        const room = /^(?:https?:\/\/)?([^/\s]+)\/room\/([^/\s]+)\/?$/i.exec(text);
        if (room) {
          if (room[2].toLowerCase().includes("missing")) {
            throw new Error("That room doesn't exist. Check the link with your host; old rooms are deleted after a while.");
          }
          // polish-setup:
          if (s === "longNames") {
            return { target: `https://${room[1]}/room/${room[2]}`, address: "archipelago.gg:38281",
              players: [{ name: LONG_NAME, game: LONG_GAME }, { name: "Mara", game: "A Link to the Past" }] } satisfies RoomLookup;
          }
          const players = s === "single" ? [{ name: "Bridge", game: "Pokemon Emerald" }] : [
            { name: "Bridge", game: "Pokemon Emerald" },
            { name: "Mara", game: "A Link to the Past" },
          ];
          const address = room[1].toLowerCase() === "archipelago.gg" ? "archipelago.gg:38281" : `${room[1]}:38281`;
          return { target: `https://${room[1]}/room/${room[2]}`, address, players } satisfies RoomLookup;
        }
        if (/^[^\s/:]+:\d+$/.test(text)) return { target: text, address: text, players: null };
        throw new Error(NOT_A_LINK);
      },
      async join(target, name, password) {
        fake.record("join", [target, name, password]);
        fake.setStatus({ kind: "connecting" });
        fake.wait(1, "join").then(() => {
          if (fake.session.status.kind !== "connecting") return;
          if (s === "password" && !password) return fake.setStatus({ kind: "refused", message: "That password isn't right." });
          if (name !== "Bridge" && name !== "Mara") {
            return fake.setStatus({ kind: "refused", message: "No player with that name is in this room." });
          }
          fake.connect(name === "Mara" ? "A Link to the Past" : "Pokemon Emerald", name, target);
        });
      },
      async disconnect() {
        fake.record("disconnect", []);
        fake.dispose();
        fake.session = idleSession();
        fake.emit({ kind: "session", value: fake.session });
      },
      async recentRooms() {
        if (s !== "recent") return [];
        return [
          { target: "https://archipelago.gg/room/aBcD123", name: "Bridge", game: "Pokemon Emerald" },
          { target: "127.0.0.1:38281", name: "Mara", game: "A Link to the Past" },
        ] satisfies RecentRoom[];
      },

      async catalogGames() {
        await fake.wait(1, "catalog");
        if (s === "catalogError") throw new Error("pallago's copy of Archipelago isn't installed, so it can't make player files.");
        if (s === "longNames") return [LONG_GAME, ...GAMES];   // polish-setup
        return GAMES;
      },
      async gameOptions(game) {
        await fake.wait(1, "options");
        if (s === "optionsError") throw new Error("Something went wrong while talking to Archipelago. Try again.");
        return game === "Pokemon Emerald" ? EMERALD : genericLayout(game);
      },
      async playerNameProblem(name) { return playerNameProblem(name); },
      async playerFileDraft(game) {
        if (s !== "draft" || game !== "Pokemon Emerald") return null;
        return { name: "Bridge", changes: { goal: 1 }, savedTo: "~/Documents/Bridge - Pokemon Emerald.yaml" } satisfies PlayerFileDraft;
      },
      async playerFileName(game, name) { return `${name} - ${game}`.replace(/[/:\\?%*|"<>]/g, "") + ".yaml"; },
      async playerFileYaml(game, name, values: { [key: string]: JsonValue }) {
        fake.record("playerFileYaml", [game, name, values]);
        return `name: ${name}\ngame: ${game}\n${game}: {}\n`;
      },
      async savePlayerFile(game, name, values, path) {
        fake.record("savePlayerFile", [game, name, values, path]);
        await fake.wait(1, "save");
        if (s === "saveError") throw new Error("Bridge's options don't fit Pokemon Emerald: goal must be one of Champion, Steven, Norman.");
      },

      async host() { return structuredClone(fake.hostView); },
      async hostAdd(paths) {
        fake.record("hostAdd", [paths]);
        fake.setHost({ phase: { kind: "reading" }, busy: true });
        await fake.wait(1, "reading");
        const players = [...fake.hostView.players];
        const problems: string[] = [];
        for (const path of paths) {
          const file = path.split(/[\\/]/).pop() ?? path;
          const name = file.replace(/\.ya?ml$/i, "");
          if (!/\.ya?ml$/i.test(file) || name.toLowerCase().includes("broken")) {
            problems.push(`${file} isn't a player file Archipelago can read.`);
          } else if (!players.some((p) => p.name === name)) {
            players.push({ id: `${path}\n${name}`, file: path, name, game: GAME_FOR[name] ?? "Pokemon Emerald" } satisfies HostPlayer);
          }
        }
        fake.setHost({ players, problems, phase: { kind: "collecting" }, busy: false });
      },
      async hostRemove(id) {
        fake.setHost({ players: fake.hostView.players.filter((p) => p.id !== id), problems: [] });
      },
      async hostCreate(route: HostRoute) {
        fake.record("hostCreate", [route]);
        fake.setHost({ phase: { kind: "creating", message: "Creating the game…" }, busy: true, problems: [] });
        await fake.wait(2, "creating");
        if (s === "hostFails") {
          const player = fake.hostView.players.at(-1)?.name ?? null;
          return fake.setHost({
            busy: false,
            phase: { kind: "failed", player, message: `${player}'s player file has an option Archipelago doesn't accept: goal "Ganon" isn't one of its choices.` },
          });
        }
        if (route.kind === "website") {
          fake.setHost({ phase: { kind: "creating", message: "Uploading to archipelago.gg…" } });
          await fake.wait(2, "uploading");
          return fake.setHost({
            busy: false,
            phase: { kind: "hosted", game: { link: "https://archipelago.gg/room/aBcD123", address: "archipelago.gg:38281", joinAddress: "archipelago.gg:38281", password: null, onThisComputer: false } },
          });
        }
        fake.setHost({ phase: { kind: "creating", message: "Starting the game on this computer…" } });
        await fake.wait(2, "starting");
        fake.setHost({
          busy: false,
          phase: { kind: "hosted", game: { link: "192.168.1.20:38281", address: "192.168.1.20:38281", joinAddress: "127.0.0.1:38281", password: route.password || null, onThisComputer: true } },
        });
      },
      async hostStop() {
        fake.record("hostStop", []);
        fake.dispose();
        fake.setHost({ phase: { kind: "collecting" }, busy: false });
      },
      async hostReset() {
        fake.record("hostReset", []);
        fake.setHost({ players: [], problems: [], phase: { kind: "collecting" }, busy: false });
      },

      async isPatchFile(path) { return isPatchFile(path); },
      async playOpen(path) {
        fake.record("playOpen", [path]);
        await fake.wait(1, "open");
        if (s === "openError") throw new Error("This file isn't a patch pallago can read.");
        // As the app does, reopening the same file keeps the run's state (Play comes back when RetroArch closes).
        const kept = fake.playView?.patch.path === path ? fake.playView : null;
        fake.playView = { ...initialPlay(s, path), ...(kept && { steps: kept.steps, running: kept.running, retroarchClosed: kept.retroarchClosed }) };
        return structuredClone(fake.playView);
      },
      async playOpenRetroarch() {
        fake.record("playOpenRetroarch", []);
      },
      async playRefresh() {
        fake.record("playRefresh", []);
        // As if the player installed the core by hand in RetroArch before coming back.
        if (s === "coreError") return fake.updateRow("core", true, "Installed");
        if (fake.playView) fake.emit({ kind: "play", value: fake.playView });
      },
      async playChooseRetroarch(path) {
        fake.record("playChooseRetroarch", [path]);
        fake.updateRow("retroArch", true, "Found");
      },
      async playInstallCore() {
        fake.record("playInstallCore", []);
        await fake.wait(2, "core");
        if (s === "coreError") {
          throw new Error("Couldn't install it automatically. Open RetroArch, choose Load Core, then Download a Core, and pick “Nintendo - Game Boy Advance (mGBA)”.");
        }
        fake.updateRow("core", true, "Installed");
      },
      async playChooseRom(path) {
        fake.record("playChooseRom", [path]);
        fake.updateRow("rom", false, "Checking…");
        await fake.wait(1, "rom");
        // finished-rom: Mystic Quest's ROM must be the one the website made from this game's file.
        if (fake.playView && siteFor(fake.playView.patch.game)?.madeFrom === "patch" && path.includes("wrong")) {
          const message = "That ROM was made from a different game's file. Make it again from this game's file.";
          fake.updateRow("rom", false, message);
          throw new Error(message);
        }
        if (s === "wrongRom") {
          fake.updateRow("rom", false, "Your own copy of the game. pallago asks once and remembers it.");
          throw new Error("That isn't the Pokemon Emerald ROM this patch needs. Choose the USA/Europe version.");
        }
        fake.updateRow("rom", true, path.split(/[\\/]/).pop() ?? path);
      },
      async playSetRoomAddress(address) {
        fake.roomAddress = address.trim();
        fake.updateRow("roomAddress", fake.roomAddress !== "");
      },
      async playStart() {
        fake.record("playStart", []);
        const titles = ["Game patched", "RetroArch opened", "Game linked", "Joining the room"];
        const steps: LaunchStepView[] = titles.map((title) => ({ title, state: { kind: "waiting" } }));
        const show = () => fake.setPlay({ steps: structuredClone(steps) });
        fake.setPlay({ running: true, retroarchClosed: false });
        for (let i = 0; i < steps.length; i++) {
          steps[i].state = { kind: "running" };
          show();
          await fake.wait(2, ["patch", "retroArch", "link", "join"][i]);
          if (s === "launchFails" && i === 2) {
            steps[i].state = { kind: "failed", message: "RetroArch didn't answer. Check the game is running in RetroArch, then try again." };
            fake.setPlay({ steps: structuredClone(steps), running: false });
            return;
          }
          steps[i].state = { kind: "done" };
        }
        fake.setPlay({ steps: structuredClone(steps), running: true });
        const patch = fake.playView!.patch;
        fake.connect(patch.game, patch.playerName, patch.server || fake.roomAddress);
        if (s === "retroarchClosed") {
          // The player quits RetroArch while the tracker is open.
          await fake.wait(4, "closed");
          fake.setPlay({ running: false, retroarchClosed: true });
        }
      },
      async playStop() {
        fake.record("playStop", []);
        fake.dispose();
        fake.setPlay({ running: false, steps: [] });
      },

      // play:
      async playSetPassword(password) {
        fake.record("playSetPassword", [password]);
      },

      // chat: the room echoes the line back, as Archipelago does.
      async say(text) {
        fake.record("say", [text]);
        const line = text.trim();
        if (!line) throw new Error("Type a message first.");
        if (fake.session.status.kind !== "connected") throw new Error("You're not connected to the room.");
        const chat = fake.session.chat;
        const id = (chat.at(-1)?.id ?? 0) + 1;
        const message = { id, kind: "Chat", parts: [{ text: fake.session.slotName, kind: "player" as const }, { text: `: ${line}`, kind: "text" as const }], atMs: fake.now() };
        fake.session = { ...fake.session, chat: [...chat, message].slice(-200) };
        fake.emit({ kind: "session", value: fake.session });
      },

      // library: a rescan takes one step; hold=scan keeps it scanning.
      async library() { return structuredClone(fake.libraryView); },
      async libraryAddFolder(path) {
        fake.record("libraryAddFolder", [path]);
        if (!fake.libraryView.folders.includes(path)) fake.libraryView.folders.push(path);
        await this.libraryRescan();
        // rom-warning: the folder holds the ROM the friends' games were waiting for.
        fake.savedGames = fake.savedGames.map((g) => ({ ...g, friends: g.friends?.map((f) => ({ ...f, needsRom: false })) ?? null }));
      },
      async libraryRemoveFolder(path) {
        fake.record("libraryRemoveFolder", [path]);
        const folders = fake.libraryView.folders.filter((f) => f !== path);
        const inside = (f: LibraryFile | null) => f !== null && folders.every((folder) => !f.path.startsWith(folder));
        fake.libraryView = {
          ...fake.libraryView, folders,
          games: fake.libraryView.games.map((g) => (inside(g.rom) ? { ...g, rom: null, playReady: false } : g)),
          unrecognised: fake.libraryView.unrecognised.filter((p) => !inside(p)),
        };
        fake.libraryView.unrecognisedCount = folders.length ? fake.libraryView.unrecognisedCount : 0;
        await this.libraryRescan();
      },
      async libraryRescan() {
        fake.record("libraryRescan", []);
        if (fake.libraryView.scanning) return;
        // hold=scan stops on the scan at 412 of 1,904 files.
        const scanTotal = fake.hold === "scan" ? 1904 : 0;
        fake.libraryView = { ...fake.libraryView, scanning: true, scanDone: scanTotal && 412, scanTotal };
        fake.emit({ kind: "library", value: fake.libraryView });
        await fake.wait(1, "scan");
        fake.libraryView = { ...fake.libraryView, scanning: false, scanDone: 0, scanTotal: 0 };
        fake.emit({ kind: "library", value: fake.libraryView });
      },
      // library-frontend: hold=art keeps a cover loading; libraryArtFail has none; other platforms (unless IGDB_COVERS lists them) and SMZ3 have none.
      async libraryArt(game) {
        fake.record("libraryArt", [game]);
        if (fake.hold === "art") return new Promise<Cover | null>(() => {});
        const platform = fake.libraryView.games.find((g) => g.name === game)?.platform ?? (game === "Stardew Valley" ? "pc" : "other");
        const style = ART[platform] ?? (IGDB_COVERS.has(game) ? IGDB_STYLE : undefined);
        if (fake.scenario === "libraryArtFail" || game === "SMZ3" || !style) return null;
        const source: CoverSource = style === IGDB_STYLE ? "igdb" : platform === "pc" ? "steam" : "libretro";
        return { image: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(coverSvg(game, style)), source };
      },
      // community: the list loads in one step (hold=list keeps it loading); an install takes one (hold=install).
      async community() {
        fake.record("community", []);
        if (fake.communityView.list.kind === "loading" && fake.scenario !== "communityOffline") {
          void fake.wait(1, "list").then(() => {
            fake.communityView = { ...fake.communityView, list: readyList(fake.communityView, fake.now(), fake.listing) };
            fake.emit({ kind: "community", value: fake.communityView });
          });
        }
        return structuredClone(fake.communityView);
      },
      async communityRetry() {
        fake.record("communityRetry", []);
        fake.communityView = { ...fake.communityView, list: { kind: "loading" } };
        return this.community();
      },
      async communityInspectFile(path) {
        fake.record("communityInspectFile", [path]);
        if (!path.toLowerCase().endsWith(".apworld")) throw new Error("This isn't a valid game file.");
        return { game: "SBURBelago", version: "2.1.0", file: path.split(/[\\/]/).pop() ?? path, replaces: null, sha256: "e3a972d2" };
      },
      async communityInstallFile(path, sha256) {
        fake.record("communityInstallFile", [path, sha256]);
        return fake.installWorld({ ...world("SBURBelago", "2.1.0"), fromFile: path.split(/[\\/]/).pop() ?? path });
      },
      async communityInstall(id) {
        fake.record("communityInstall", [id]);
        const listed = fake.communityView.list.kind === "ready" ? fake.communityView.list.worlds.find((w) => w.id === id) : undefined;
        if (!listed) throw new Error("That game isn't on the community list any more. Reload the list.");
        // community-library: libraryCommunity's Time Rifters download fails.
        if (fake.scenario.startsWith("libraryCommunity") && id === "timerifters") {
          fake.communityView = { ...fake.communityView, busy: listed.game };
          fake.emit({ kind: "community", value: fake.communityView });
          await fake.wait(1, "install");
          fake.communityView = { ...fake.communityView, busy: null };
          fake.emit({ kind: "community", value: fake.communityView });
          throw new Error(`The download of ${listed.game} failed. Try again later.`);
        }
        // changed-world: in the *Changed scenarios SBURBelago's newest file was changed after it was listed, so 2.0.3 installs.
        if (fake.scenario.endsWith("Changed") && id === "sburbelago") {
          const changed: ChangedWorld = { id, game: listed.game, version: listed.version, repo: listed.repo, sha256: "9f2c41d0", size: 4102,
            installed: "2.0.3", message: `${listed.game} ${listed.version} was changed after it was listed, so pallago installed 2.0.3 instead.` };
          await fake.installWorld({ ...world(listed.game, "2.0.3"), repo: listed.repo, listId: id });
          fake.communityView = { ...fake.communityView, changed };
          fake.communityView.list = relist(fake.communityView, fake.listing);
          fake.emit({ kind: "community", value: fake.communityView });
          return structuredClone(fake.communityView);
        }
        return fake.installWorld({ ...world(listed.game, listed.version), repo: listed.repo, listId: id });
      },
      async communityInstallChanged(id, version, sha256) {
        fake.record("communityInstallChanged", [id, version, sha256]);
        const changed = fake.communityView.changed;
        if (changed?.id !== id || changed.version !== version || changed.sha256 !== sha256) {
          throw new Error("That file changed again after you confirmed, so pallago didn't install it.");
        }
        return fake.installWorld({ ...world(changed.game, version), repo: changed.repo, listId: id, unchecked: true });
      },
      async communityRemove(path) {
        fake.record("communityRemove", [path]);
        const installed = fake.communityView.installed.filter((w) => w.path !== path);
        // changed-world: a changed-file offer for the removed world goes with it.
        const gone = fake.communityView.installed.find((w) => w.path === path)?.listId;
        const changed = gone && fake.communityView.changed?.id === gone ? null : fake.communityView.changed;
        fake.communityView = { ...fake.communityView, installed, changed };
        fake.communityView.list = relist(fake.communityView, fake.listing);
        fake.emit({ kind: "community", value: fake.communityView });
        return structuredClone(fake.communityView);
      },
      async communityShowAfterDark(on) {
        fake.record("communityShowAfterDark", [on]);
        fake.communityView = { ...fake.communityView, showAfterDark: on };
        fake.communityView.list = relist(fake.communityView, fake.listing);
        fake.emit({ kind: "community", value: fake.communityView });
        return structuredClone(fake.communityView);
      },
      async communityShowNonGames(on) {
        fake.record("communityShowNonGames", [on]);
        fake.communityView = { ...fake.communityView, showNonGames: on };
        fake.communityView.list = relist(fake.communityView, fake.listing);
        fake.emit({ kind: "community", value: fake.communityView });
        return structuredClone(fake.communityView);
      },
      async isWorldFile(path) {
        return /\.apworld$/i.test(path);
      },

      // overlay: port 38291 is taken in the overlayPortInUse scenario; Preview tells the fake widget pages through a BroadcastChannel.
      async overlay() {
        fake.record("overlay", []);
        return structuredClone(fake.overlayView);
      },
      async overlaySet(on, port) {
        fake.record("overlaySet", [on, port]);
        const taken = on && fake.scenario === "overlayPortInUse" && port === OVERLAY_PORT;
        fake.setOverlay({
          on, port, running: on && !taken, previewing: false,
          error: taken ? `Port ${port} is already in use by another program. Pick another port, like ${port + 1}.` : null,
        });
        return structuredClone(fake.overlayView);
      },
      async overlaySetWidget(widget, settings) {
        fake.record("overlaySetWidget", [widget, settings]);
        fake.setOverlay({ widgets: { ...fake.overlayView.widgets, [widget]: settings } });
        return structuredClone(fake.overlayView);
      },
      async overlayPreview() {
        fake.record("overlayPreview", []);
        if (!fake.overlayView.running) throw new Error("Turn the overlay on to preview it.");
        fake.setOverlay({ previewing: true });
        fakeOverlayChannel()?.postMessage({ kind: "preview" });
        fake.later(40, () => fake.setOverlay({ previewing: false }));
      },
      async overlayShowRecap(show) {
        fake.record("overlayShowRecap", [show]);
        fake.setOverlay({ recap: show });
        fakeOverlayChannel()?.postMessage({ kind: "recap", visible: show });
        return structuredClone(fake.overlayView);
      },
      async overlayResetSession() {
        fake.record("overlayResetSession", []);
      },
      // recipes: every call is for the one recipe, Stardew Valley.
      async recipes() {
        fake.record("recipes", []);
        const { id, game, status } = fake.recipeView;
        return [{ id, game, title: game, description: "Stardew Valley is an open-ended country-life RPG. You can farm, fish, mine, fight, complete quests, befriend villagers, and uncover dark secrets.", status }];
      },
      async recipeOpen(id) {
        fake.record("recipeOpen", [id]);
        known(id);
        return structuredClone(fake.recipeView);
      },
      async recipeChooseFolder(id, path) {
        fake.record("recipeChooseFolder", [id, path]);
        known(id);
        if (!path.includes("Stardew")) {
          throw new Error("That folder doesn't hold Stardew Valley. Choose the folder it's installed in, the one with Stardew Valley.dll.");
        }
        fake.setRecipe(foundView(path));
        return structuredClone(fake.recipeView);
      },
      async recipePrepare(id) {
        fake.record("recipePrepare", [id]);
        known(id);
        fake.setRecipe({ busy: "Downloading…" });
        fake.recipeProgress({ stage: "Downloading SMAPI-4.5.2-installer.zip", done: 17_301_504, total: 41_889_142 });
        await fake.wait(1, "prepare");
        fake.setRecipe({ busy: null });
        const loaderTooOld = fake.scenario === "recipeLoaderTooOld";
        return {
          folder: fake.recipeView.folder ?? "",
          add: loaderTooOld ? [] : MOD_FILES,
          replace: [],
          runs: loaderTooOld ? [] : [SMAPI_RUN],
          notes: loaderTooOld ? ["Your own mod loader (version 3.18.6) is too old for the Archipelago mod. pallago won't change it: update it yourself."] : [],
        };
      },
      async recipeInstall(id) {
        fake.record("recipeInstall", [id]);
        known(id);
        fake.setRecipe({ busy: "Setting up…" });
        fake.recipeProgress({ stage: "Running the installer", done: 0, total: 0 });
        await fake.wait(1, "install");
        fake.recipeProgress({ stage: "Copying files", done: 4, total: MOD_FILES.length });
        await fake.wait(1, "installCopy");
        fake.setRecipe({ ...readyView(), folder: fake.recipeView.folder });
        return structuredClone(fake.recipeView);
      },
      async recipeRemove(id) {
        fake.record("recipeRemove", [id]);
        known(id);
        fake.setRecipe({ busy: "Removing…" });
        fake.recipeProgress({ stage: "Removing pallago's files", done: 3, total: MOD_FILES.length });
        await fake.wait(1, "remove");
        fake.setRecipe({ ...foundView(fake.recipeView.folder ?? FOLDER) });
        // runfix-setup: what the loader and the game added in the folders the recipe owns goes too.
        const removal: RecipeRemoval = {
          removed: [...MOD_FILES, ...OWNED_ADDED], restored: ["Contents/MacOS/steam_appid.txt"],
          left: [], problem: null, matches: true,
        };
        return removal;
      },
      async recipeDeleteLeftovers(id) {
        fake.record("recipeDeleteLeftovers", [id]);
        known(id);
        const removed = fake.recipeView.leftovers;
        if (removed.length === 0) throw new Error("Nothing is left over from setup.");
        fake.setRecipe({ busy: "Deleting…" });
        await fake.wait(1, "deleteLeftovers");
        fake.setRecipe({ busy: null, leftovers: [] });
        const removal: RecipeRemoval = { removed, restored: [], left: [], problem: null, matches: true };
        return removal;
      },
      async recipeKeepLeftovers(id) {
        fake.record("recipeKeepLeftovers", [id]);
        known(id);
        fake.setRecipe({ leftovers: [] });
        return structuredClone(fake.recipeView);
      },
      async recipePlay(id, address, slot, password) {
        fake.record("recipePlay", [id, address, slot, password]);
        known(id);
        if (address.trim() === "" || slot.trim() === "") throw new Error("Enter the address and your name first.");
        if (fake.recipeView.running) throw new Error("The game is already running.");
        fake.setRecipe({ running: true });
        return structuredClone(fake.recipeView);
      },

      // twitch: every call returns the view after the change. Timed steps re-check the state first, so a cancel mid-way wins.
      async twitch() {
        fake.record("twitch", []);
        return structuredClone(fake.twitchView);
      },
      async twitchConnect() {
        fake.record("twitchConnect", []);
        const { kind } = fake.twitchView.account;
        if (kind === "disconnected" || kind === "signedOut") {
          fake.setTwitch({ account: { kind: "waiting", ...TWITCH_CODE }, accountError: null });
          const failed = fake.scenario === "twitchConnectFailed";
          fake.later(1, () => {
            if (fake.twitchView.account.kind !== "waiting") return;
            fake.setTwitch(failed
              ? { account: { kind: "disconnected" }, accountError: CONNECT_FAILED }
              : { account: CONNECTED, accountError: null });
          });
        }
        return structuredClone(fake.twitchView);
      },
      async twitchCancelConnect() {
        fake.record("twitchCancelConnect", []);
        if (fake.twitchView.account.kind === "waiting") fake.setTwitch({ account: { kind: "disconnected" } });
        return structuredClone(fake.twitchView);
      },
      async twitchDisconnect() {
        fake.record("twitchDisconnect", []);
        fake.setTwitch({ account: { kind: "disconnected" }, now: null });
        return structuredClone(fake.twitchView);
      },
      async twitchStart(question) {
        fake.record("twitchStart", [question]);
        const q = fake.twitchView.questions.find((x) => x.question === question);
        if (!q) throw new Error("Pallago has no such question.");
        if (!q.canStart) {
          fake.setTwitch({ notice: q.whyNot });
        } else {
          fake.setTwitch({ now: openPrediction(fake.twitchView, question, "starting", "Opening at Twitch…"), notice: null });
          fake.later(1, () => {
            const now = fake.twitchView.now;
            if (now?.phase !== "starting") return;
            fake.setTwitch({ now: { ...now, phase: "betting", progress: `Betting, ${fake.twitchView.settings.windowSeconds} s left` } });
          });
        }
        return structuredClone(fake.twitchView);
      },
      async twitchCancel() {
        fake.record("twitchCancel", []);
        const open = fake.twitchView.now;
        if (open && open.phase !== "ending") {
          fake.setTwitch({ now: { ...open, phase: "ending", progress: `Settling: ${CANCELLED}` } });
          fake.later(1, () => {
            if (fake.twitchView.now?.question !== open.question) return;
            const recent = [{ question: open.question, title: open.title, result: CANCELLED }, ...fake.twitchView.recent];
            fake.setTwitch({ now: null, recent: recent.slice(0, 10) });
          });
        }
        return structuredClone(fake.twitchView);
      },
      async twitchSetAuto(question, on) {
        fake.record("twitchSetAuto", [question, on]);
        fake.setTwitch({ questions: fake.twitchView.questions.map((q) => (q.question === question ? { ...q, auto: on } : q)) });
        return structuredClone(fake.twitchView);
      },
      async twitchSetSettings(settings) {
        fake.record("twitchSetSettings", [settings]);
        fake.setTwitch({
          settings: {
            windowSeconds: clamp(settings.windowSeconds, 30, 300),
            gapSeconds: clamp(settings.gapSeconds, 0, 1800),
            checkCount: clamp(settings.checkCount, 3, 30),
          },
        });
        return structuredClone(fake.twitchView);
      },
      async twitchPause(paused) {
        fake.record("twitchPause", [paused]);
        fake.setTwitch({ paused });
        return structuredClone(fake.twitchView);
      },
      // flows:
      async games() {
        fake.record("games", []);
        if (fake.hold === "games") await fake.wait(1, "games");
        if (fake.firstTime("runsFail")) throw new Error("pallago couldn't read your runs.");
        return fake.savedGames.map((g) => fake.savedCopy(g)).sort((a, b) => (b.playedMs ?? b.createdMs) - (a.playedMs ?? a.createdMs));
      },
      async runsSort() { return fake.runsSort; },
      async setRunsSort(sort) { fake.record("setRunsSort", [sort]); fake.runsSort = sort; },
      async gameNew(game, recipe, name, values, title) {
        fake.record("gameNew", [game, recipe, name, values, title]);
        const problem = playerNameProblem(name);
        if (problem) throw new Error(problem);
        const runTitle = fake.runTitle(title);
        if (fake.startView?.running) throw new Error("pallago is already starting a game.");
        fake.gameCount += 1;
        const saved: SavedGame = {
          id: `g${fake.gameCount}`, game, start: recipe ? { kind: "recipe", id: recipe } : { kind: "rom" }, name, title: runTitle,
          createdMs: fake.now(), playedMs: null, done: 0, total: 0, starting: false, joined: false,
          friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false,
        };
        fake.savedGames = [...fake.savedGames, saved];
        fake.startGame(saved);
        return fake.savedCopy(saved);
      },
      async gameStart(id) {
        fake.record("gameStart", [id]);
        if (fake.startView?.running && fake.startView.gameId !== id) throw new Error("pallago is already starting a game.");
        const game = fake.savedGames.find((g) => g.id === id);
        if (!game) throw new Error("pallago doesn't remember that game.");
        if (!fake.startView?.running) fake.startGame(game);
      },
      async gameAnswer(yes) {
        fake.record("gameAnswer", [yes]);
        fake.resolveAnswer(yes);
      },
      async gameCancel() {
        fake.record("gameCancel", []);
        fake.startRun += 1;
        fake.resolveAnswer(false);
        if (fake.startView) fake.stopStart();
      },
      async gameForget(id) {
        fake.record("gameForget", [id]);
        if (fake.scenario === "runsDeleteFails") throw new Error("Couldn't forget the game: the disk is full.");
        if (fake.startView?.running && fake.startView.gameId === id) throw new Error("That game is starting. Stop it first.");
        const gone = fake.savedGames.find((g) => g.id === id);
        if (gone && fake.isLive(gone)) fake.hangUp();
        fake.savedGames = fake.savedGames.filter((g) => g.id !== id);
      },
      async gameStartView() { return fake.startView ? structuredClone(fake.startView) : null; },
      async gameSaveSettings(id, path) { fake.record("gameSaveSettings", [id, path]); },
      // runfix-flow:
      async gameLaunch(id) { await fake.launchGame(id); },
      // invited: a link lists Bridge (Stardew Valley, a PC game) and Mara (Pokemon Emerald, which needs the friend's file).
      async inviteLookUp(input) {
        fake.record("inviteLookUp", [input]);
        const text = input.trim();
        await fake.wait(1, "lookUp");
        const room = /^(?:https?:\/\/)?([^/\s]+)\/room\/([^/\s]+)\/?$/i.exec(text);
        if (room) {
          if (room[2].toLowerCase().includes("missing")) throw new Error(`This game is gone from ${room[1]}. Check the link with your friend.`);
          const players = fake.scenario === "inviteFinalFantasy"
          ? [{ name: "Bridge", game: "Final Fantasy" }]
          : [{ name: "Bridge", game: "Stardew Valley" }, { name: "Mara", game: "Pokemon Emerald" }];
          return { target: `https://${room[1]}/room/${room[2]}`, address: `${room[1]}:38281`, players } satisfies RoomLookup;
        }
        if (/^[^\s/:]+:\d+$/.test(text)) return { target: text, address: text, players: null };
        throw new Error(INVITE_NOT_A_LINK);
      },
      async gameJoin(target, name, game, title) {
        fake.record("gameJoin", [target, name, game, title]);
        const problem = playerNameProblem(name);
        if (problem) throw new Error(problem);
        return fake.joinGame(game, name, fake.runTitle(title));
      },
      async gameJoinFile(path, title) {
        fake.record("gameJoinFile", [path, title]);
        if (!isPatchFile(path)) throw new Error("pallago can't use that file here. Drop the file your friend sent, or paste their link.");
        const saved = fake.joinGame("Pokemon Emerald", "Bridge", fake.runTitle(title), true);
        return saved;
      },
      async gameRename(id, title) {
        fake.record("gameRename", [id, title]);
        const game = fake.savedGames.find((g) => g.id === id);
        if (!game) throw new Error("pallago doesn't remember that game.");
        fake.putGame({ ...game, title: fake.runTitle(title) });
        return fake.savedCopy(fake.savedGames.find((g) => g.id === id)!);
      },
      async gameSetPassword(id, password) {
        fake.record("gameSetPassword", [id, "(hidden)"]);
        fake.passwords.set(id, password);
        await this.gameStart(id);
      },
      async gameAddFile(id, path) {
        fake.record("gameAddFile", [id, path]);
        // finished-rom: a ROM made for another player's file is refused where the game stopped.
        const saved = fake.savedGames.find((g) => g.id === id);
        if (saved && siteFor(saved.game) && path.toLowerCase().includes("ash")) {
          fake.failStep("setUp", `That ROM was made for Ash, but you're ${saved.name} in this game.`, "chooseFile");
          return;
        }
        fake.friendFiles.add(id);
        await this.gameStart(id);
      },
      // finished-rom: the two files the website gave the player; the ROM and the settings file are checked by name.
      async siteFiles(game, paths) {
        fake.record("siteFiles", [game, paths]);
        const rom = paths.find((p) => p.endsWith(".nes"));
        const settings = paths.find((p) => p.endsWith(".yaml"));
        if (paths.length !== 2 || !rom || !settings) {
          throw new Error("Choose both files the website gave you: the game (.nes) and your settings file (.yaml).");
        }
        if (paths.some((p) => p.includes("wrong"))) {
          throw new Error("That settings file is for another game. Choose the one finalfantasyrandomizer.com gave you.");
        }
        return { name: "Ash", rom, settings } satisfies SiteFiles;
      },
      async gameNewFromSite(game, rom, settings, friends, title) {
        fake.record("gameNewFromSite", [game, rom, settings, friends, title]);
        const runTitle = fake.runTitle(title);
        if (!friends && fake.startView?.running) throw new Error("pallago is already starting a game.");
        fake.gameCount += 1;
        const saved: SavedGame = {
          id: `g${fake.gameCount}`, game, start: { kind: "rom" }, name: "Ash", title: runTitle,
          createdMs: fake.now(), playedMs: null, done: 0, total: 0, starting: false, joined: false,
          friends: friends ? [] : null, collecting: friends, website: false, finished: false, link: null, live: false, running: false,
        };
        fake.siteRoms.add(saved.id);
        fake.savedGames = [...fake.savedGames, saved];
        if (!friends) fake.startGame(saved);
        return fake.savedCopy(saved);
      },
      // friends:
      async friendsNew(game, recipe, name, values, title) {
        fake.record("friendsNew", [game, recipe, name, values, title]);
        const problem = playerNameProblem(name);
        if (problem) throw new Error(problem);
        const runTitle = fake.runTitle(title);
        fake.gameCount += 1;
        const saved: SavedGame = {
          id: `g${fake.gameCount}`, game, start: recipe ? { kind: "recipe", id: recipe } : { kind: "rom" }, name, title: runTitle,
          createdMs: fake.now(), playedMs: null, done: 0, total: 0, starting: false, joined: false,
          friends: [], collecting: true, website: false, finished: false, link: null, live: false, running: false,
        };
        fake.savedGames = [...fake.savedGames, saved];
        return fake.savedCopy(saved);
      },
      async friendsAdd(id, path) {
        fake.record("friendsAdd", [id, path]);
        const saved = fake.collectingGame(id);
        await fake.wait(1, "reading");
        const base = path.split(/[\\/]/).pop()!.replace(/\.[^.]*$/, "");
        if (base.toLowerCase().includes("broken")) {
          throw new Error("pallago couldn't read that file. Ask your friend to make it again with \"I don't have a link yet\".");
        }
        if (base.toLowerCase().includes("kirby")) {
          throw new Error("This file is for Kirby's Dream Land, which pallago doesn't have yet. Add Kirby's Dream Land in Community games (under Advanced), then add the file again.");
        }
        const friend: Friend = { name: base, game: FRIEND_GAMES[base] ?? "Pokemon Emerald", missing: false, needsRom: false, romAddable: true };
        const taken = [saved.name, ...(saved.friends ?? []).filter((f) => !f.missing).map((f) => f.name)];
        if (taken.some((n) => n.toLowerCase() === base.toLowerCase())) {
          throw new Error(`${base} is already in this game. Each player needs their own name: ask your friend to make the file again with another name.`);
        }
        fake.putGame({ ...saved, friends: [...(saved.friends ?? []).filter((f) => f.name !== base), friend] });
        return fake.savedCopy(fake.savedGames.find((g) => g.id === id)!);
      },
      async friendsRemove(id, name) {
        fake.record("friendsRemove", [id, name]);
        const saved = fake.collectingGame(id);
        fake.putGame({ ...saved, friends: (saved.friends ?? []).filter((f) => f.name !== name) });
        return fake.savedCopy(fake.savedGames.find((g) => g.id === id)!);
      },
      async friendsStart(id, website) {
        fake.record("friendsStart", [id, website]);
        const saved = fake.collectingGame(id);
        if (!saved.friends?.length) throw new Error("Add a friend's file first.");
        if (fake.startView?.running && fake.startView.gameId !== id) throw new Error("pallago is already starting a game.");
        fake.putGame({ ...saved, website });
        fake.startGame(fake.savedGames.find((g) => g.id === id)!);
      },

      onEvent(handler) {
        fake.handlers.add(handler);
        return () => fake.handlers.delete(handler);
      },
    };
  }

  // overlay:
  private setOverlay(change: Partial<OverlayView>) {
    this.overlayView = { ...this.overlayView, ...change };
    this.emit({ kind: "overlay", value: this.overlayView });
  }

  private updateRow(row: ChecklistItem["row"], done: boolean, detail?: string) {
    if (!this.playView) return;
    this.setPlay({
      checklist: this.playView.checklist.map((i) => (i.row === row ? { ...i, done, detail: detail ?? i.detail } : i)),
    });
  }

  private makeShell(): Shell {
    const fake = this;
    const s = this.scenario;
    return {
      async pickFiles(title, extensions, multiple) {
        fake.record("pickFiles", [title, extensions, multiple]);
        if (s === "cancel") return null;
        // finished-rom: the two files the website gave the player; the wrong pair in libraryFinishedRomWrong.
        if (title.startsWith("Choose the two files")) {
          return s === "libraryFinishedRomWrong"
            ? ["/home/player/Downloads/Ash.nes", "/home/player/Downloads/wrong.yaml"]
            : ["/home/player/Downloads/Ash.nes", "/home/player/Downloads/Ash.yaml"];
        }
        if (title.includes("ROM from")) return [s === "inviteFinalFantasy" ? "/home/player/Downloads/Ash.nes" : "/home/player/Downloads/Bridge.nes"];
        if (s === "libraryFinishedRomWrong" && title === "Choose your ROM") return ["/home/player/ROMs/wrong-game.sfc"];
        // community:
        if (extensions.includes("apworld")) return ["/home/player/Downloads/sburbelago.apworld"];
        if (extensions.includes("yaml")) {
          // friends:
          if (s === "friendUnknown") return ["/home/player/Downloads/Kirby.yaml"];
          if (s === "broken") return ["/home/player/Downloads/Bridge.yaml", "/home/player/Downloads/broken.yaml"];
          // polish-setup:
          if (s === "longNames") return [`/home/player/Downloads/${LONG_NAME}.yaml`, "/home/player/Downloads/Mara.yaml"];
          return ["/home/player/Downloads/Bridge.yaml", "/home/player/Downloads/Mara.yaml"].slice(0, multiple ? 2 : 1);
        }
        if (title.toLowerCase().includes("retroarch")) return ["/opt/RetroArch/retroarch"];
        if (title.toLowerCase().includes("rom")) return ["/home/player/ROMs/Pokemon - Emerald Version (USA, Europe).gba"];
        return [s === "notPatch" ? "/home/player/Downloads/notes.txt" : "/home/player/Downloads/AP_12345_P1_Bridge.apemerald"];
      },
      async pickSavePath(title, suggestedName) {
        fake.record("pickSavePath", [title, suggestedName]);
        return s === "cancel" ? null : `/home/player/Documents/${suggestedName}`;
      },
      async openLink(url) {
        fake.opened.push(url);
      },
      onOpenFiles(handler) {
        fake.openHandlers.add(handler);
        return () => fake.openHandlers.delete(handler);
      },
      async copyText(text) {
        fake.record("copyText", [text]);
      },
      async setWindowTitle(title) {
        fake.record("setWindowTitle", [title]);
      },
      async showInFolder(path) {
        fake.record("showInFolder", [path]);
      },
      onFileDrop(handler) {
        fake.dropHandlers.add(handler);
        return () => fake.dropHandlers.delete(handler);
      },
      // library:
      async pickFolder(title) {
        fake.record("pickFolder", [title]);
        return s === "cancel" ? null : "/home/player/ROMs";
      },
      onWindowFocus(handler) {
        // The browser's own focus event stands in for the window becoming active again.
        const onFocus = () => handler();
        fake.focusHandlers.add(handler);
        globalThis.window?.addEventListener("focus", onFocus);
        return () => {
          fake.focusHandlers.delete(handler);
          globalThis.window?.removeEventListener("focus", onFocus);
        };
      },
    };
  }

  // community:
  private async installWorld(added: InstalledWorld): Promise<CommunityView> {
    this.communityView = { ...this.communityView, busy: added.game, changed: null };
    this.emit({ kind: "community", value: this.communityView });
    await this.wait(1, "install");
    const installed = [...this.communityView.installed.filter((w) => w.game !== added.game), added]
      .sort((a, b) => a.game.localeCompare(b.game));
    this.communityView = { ...this.communityView, busy: null, installed };
    this.communityView.list = relist(this.communityView, this.listing);
    this.emit({ kind: "community", value: this.communityView });
    return structuredClone(this.communityView);
  }

  /** Acts as if the file manager opened these files with Pallago. */
  openFiles(paths: string[]) {
    for (const h of this.openHandlers) h(paths);
  }

  /** Acts as if files were dragged over, dropped on, or taken away from the window. */
  dropFiles(drop: FileDrop) {
    for (const h of this.dropHandlers) h(drop);
  }

  /** Acts as if the window became the active one again. */
  focusWindow() {
    for (const h of this.focusHandlers) h();
  }

  // runfix-setup: the stage now, kept on the view and sent as the core sends it.
  private recipeProgress(progress: RecipeProgress) {
    this.recipeView = { ...this.recipeView, progress };
    this.emit({ kind: "recipeProgress", value: { id: this.recipeView.id, progress } });
  }

  // recipes:
  private setRecipe(change: Partial<RecipeView>) {
    // runfix-setup: a stage only lasts while busy, as the core keeps it.
    this.recipeView = { ...this.recipeView, ...change };
    if (this.recipeView.busy === null) this.recipeView.progress = null;
    this.emit({ kind: "recipe", value: this.recipeView });
  }

  // twitch:
  private setTwitch(change: Partial<TwitchView>) {
    this.twitchView = refreshTwitch({ ...this.twitchView, ...change });
    this.emit({ kind: "twitch", value: this.twitchView });
  }

  // flows:
  private savedCopy(g: SavedGame): SavedGame {
    const live = this.isLive(g);
    // shortcut: a PC game is tracked per recipe, so a second run of it counts as running while the first one's window is open.
    const running = g.start.kind === "recipe" ? this.recipeView.running && live : this.playView?.running === true && this.playingRun === g.id;
    return structuredClone({ ...g, starting: this.startView?.running === true && this.startView.gameId === g.id, live, running });
  }

  /** The player quits the game pallago started: a PC game's window closes, or RetroArch closes with the ROM game. */
  closeGame() {
    if (this.recipeView.running) this.setRecipe({ running: false });
    if (this.playView?.running) this.setPlay({ running: false, retroarchClosed: true });
  }

  /** True the first time a named scenario step is reached, so a retry goes on. */
  private firstTime(name: string): boolean {
    if (this.scenario !== name || this.spent.has(name)) return false;
    this.spent.add(name);
    return true;
  }

  private setStart(change: Partial<StartView>) {
    if (!this.startView) return;
    this.startView = { ...this.startView, ...change };
    this.emit({ kind: "start", value: this.startView });
  }

  private setStep(step: StartStep, change: Partial<StartStepView>) {
    if (!this.startView) return;
    this.setStart({ steps: this.startView.steps.map((s) => (s.step === step ? { ...s, ...change } : s)) });
  }

  private failStep(step: StartStep, message: string, fix: StartFix) {
    this.setStep(step, { state: { kind: "failed", message }, fix });
    this.setStart({ running: false });
  }

  /** "Stopping": the start is no longer running, asks nothing, and a running step goes back to waiting. */
  private stopStart() {
    if (!this.startView) return;
    this.setStart({
      running: false, ask: null,
      steps: this.startView.steps.map((s): StartStepView => (s.state.kind === "running" ? { ...s, state: { kind: "waiting" } } : s)),
    });
  }

  private resolveAnswer(yes: boolean) {
    const answer = this.startAnswer;
    this.startAnswer = null;
    answer?.(yes);
  }

  private ask(ask: StartAsk): Promise<boolean> {
    return new Promise((resolve) => {
      this.startAnswer = resolve;
      this.setStart({ ask });
    });
  }

  // friends: the game a friend change is for; only one still collecting its players.
  private collectingGame(id: string): SavedGame {
    const saved = this.savedGames.find((g) => g.id === id);
    if (!saved) throw new Error("pallago doesn't remember that game.");
    if (!saved.collecting) throw new Error("This game has already started, so its players can't change.");
    return saved;
  }

  /** The title to keep for what the player typed, as the core does: trimmed, empty picks the next generated one. */
  private runTitle(given?: string | null): string {
    const title = (given ?? "").trim();
    if (title.length > 40) throw new Error("That name is too long. Use 40 characters or fewer.");
    return title || GENERATED_TITLES[this.gameCount % GENERATED_TITLES.length];
  }

  private putGame(saved: SavedGame) {
    this.savedGames = this.savedGames.map((g) => (g.id === saved.id ? saved : g));
  }

  // invited:
  private joinGame(game: string, name: string, title: string, withFile = false): SavedGame {
    if (this.startView?.running) throw new Error("pallago is already starting a game.");
    this.gameCount += 1;
    const saved: SavedGame = {
      id: `g${this.gameCount}`, game, start: game === "Stardew Valley" ? { kind: "recipe", id: RECIPE_ID } : { kind: "rom" }, name, title,
      createdMs: this.now(), playedMs: null, done: 0, total: 0, starting: false, joined: true,
      friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false,
    };
    if (withFile) this.friendFiles.add(saved.id);
    this.savedGames = [...this.savedGames, saved];
    this.startGame(saved);
    return this.savedCopy(saved);
  }

  /** The joined start's first step: find the friend's game, then join it. Returns false when it stopped. */
  private async joinStep(game: SavedGame, live: () => boolean): Promise<boolean> {
    this.setStep("room", { state: { kind: "running" } });
    await this.wait(2, "room");
    if (!live()) return false;
    if (this.scenario === "inviteGone") {
      this.failStep("room", "This game is gone from archipelago.gg.", "forget");
      return false;
    }
    if (this.scenario === "invitePassword" && !this.passwords.has(game.id)) {
      this.failStep("room", "This game has a password. Ask your friend for it.", "password");
      return false;
    }
    // A bare address names no title; the joined tracker does.
    if (!game.game) {
      const title = "Stardew Valley";
      this.savedGames = this.savedGames.map((g) => (g.id === game.id ? { ...g, game: title, start: { kind: "recipe", id: RECIPE_ID } } : g));
      const fresh = freshStart({ ...game, game: title, start: { kind: "recipe", id: RECIPE_ID } });
      this.setStart({ game: title, steps: this.startView!.steps.map((s) => (s.step === "room" ? s : fresh.steps.find((f) => f.step === s.step)!)) });
    }
    const title = this.savedGames.find((g) => g.id === game.id)!.game;
    this.setStep("room", { state: { kind: "done" } });
    this.setStart({ details: { address: "archipelago.gg:38281", slot: game.name, password: this.passwords.get(game.id) ?? "", seed: "" } });
    this.trackRun(game.id, title, game.name, "archipelago.gg:38281");
    return true;
  }

  private startGame(game: SavedGame) {
    const run = ++this.startRun;
    this.startView = freshStart(game);
    this.emit({ kind: "start", value: this.startView });
    void this.runStart(game.id, run);
  }

  /** The scripted start: four steps, each waiting on `wait`, stopping when a newer start or a cancel bumps the run. */
  private async runStart(id: string, run: number) {
    const live = () => this.startRun === run;
    // Connected to another run: ask before this start leaves it. A run hosted here stops with it.
    const first = this.savedGames.find((g) => g.id === id)!;
    if (this.inRoomNow() && !this.isLive(first)) {
      const from = this.savedGames.find((g) => this.isLive(g))?.title || this.session.game;
      const hostedHere = this.tracking?.room.startsWith("127.0.0.1") && !first.joined && !first.website;
      const hostsHere = !first.joined && !first.website;
      const message = hostedHere && hostsHere
        ? `You're playing ${from}, which runs on this computer. Leave it, stop it and start ${first.title}?`
        : `You're playing ${from}. Leave it and start ${first.title}?`;
      const yes = await this.ask({ kind: "leave", message });
      if (!live()) return;
      if (!yes) return this.stopStart();
      this.setStart({ ask: null });
      if (hostedHere && hostsHere) this.hangUp();
    }
    // invited: someone else's game is joined, not shuffled or hosted here.
    if (this.savedGames.find((g) => g.id === id)!.joined && !(await this.joinStep(this.savedGames.find((g) => g.id === id)!, live))) return;
    const game = this.savedGames.find((g) => g.id === id)!;
    const title = game.game;
    const player = game.name;
    const recipe = game.start.kind === "recipe";
    const site = siteFor(title);

    if (!game.joined && this.firstTime("startReplace")) {
      const yes = await this.ask({ kind: "replace", message: "Pokemon Emerald's game is running on this computer. Stop it and start this one?" });
      if (!live()) return;
      if (!yes) return this.stopStart();
      this.setStart({ ask: null });
    }

    // flows: a remembered game whose shuffled game is gone is never shuffled again.
    if (game.playedMs !== null && this.firstTime("startFilesMissing")) {
      return this.failStep("shuffle", "This game's files are missing from this computer.", "forget");
    }
    if (game.joined) { /* invited: joinStep did the first step. */ }
    else if (game.playedMs !== null) this.setStep("shuffle", { state: { kind: "done" } });
    else {
      this.setStep("shuffle", { state: { kind: "running" } });
      await this.wait(2, "shuffle");
      if (!live()) return;
      // friends: a friend's kept file is gone.
      if (game.friends?.some((f) => f.missing)) {
        return this.failStep("shuffle", "A friend's file is missing from this computer. Remove them and add their file again.", "invite");
      }
      if (this.firstTime("startFail")) {
        return this.failStep("shuffle", `Couldn't shuffle the game: one of ${title}'s settings has a value it doesn't accept.`, "retry");
      }
      this.setStep("shuffle", { state: { kind: "done" } });
      // friends: once shuffled, the players are fixed.
      this.putGame({ ...game, collecting: false });
    }

    if (!game.joined) {
      this.setStep("room", { state: { kind: "running" } });
      await this.wait(2, "room");
      if (!live()) return;
      this.setStep("room", { state: { kind: "done" } });
      // runs: a website game with friends is online at the invite link, and keeps it.
      if (game.website && game.friends !== null) this.putGame({ ...this.savedGames.find((g) => g.id === game.id)!, link: "https://archipelago.gg/room/aBcD123" });
      const address = game.website ? "archipelago.gg:38281" : "127.0.0.1:38281";
      this.setStart({ details: { address, slot: player, password: "", seed: "48213207" } });
      // friends: a game with friends is online for them to join.
      if (game.friends !== null) this.setStart({ invite: game.website ? "https://archipelago.gg/room/aBcD123" : "192.168.1.20:38281" });
      // friends: on this computer, the file each friend's ROM game needs.
      if (game.friends !== null && !game.website) {
        const friendFiles = game.friends.filter((f) => f.game !== "Stardew Valley")
          .map((f) => ({ name: f.name, path: `/home/player/.local/share/pallago/games/${game.id}/AP_48213207_P2_${f.name}.aplttp` }));
        this.setStart({ friendFiles });
      }
      this.trackRun(id, title, player, address);
    }

    this.setStep("setUp", { state: { kind: "running" } });
    await this.wait(1, "setUp");
    if (!live()) return;
    if (recipe) {
      if (this.firstTime("startNotFound")) {
        return this.failStep("setUp", `pallago couldn't find ${title}. Choose its folder.`, "chooseFolder");
      }
      if (this.recipeView.status.kind !== "ready") {
        const plan = { folder: this.recipeView.folder ?? "", add: MOD_FILES, replace: [], runs: [SMAPI_RUN], notes: [] };
        const yes = await this.ask({ kind: "allow", plan });
        if (!live()) return;
        if (!yes) return this.stopStart();
        this.setStart({ ask: null });
        // runfix-progress: setting up reports its stages as the core does; hold=setUpInstall or setUpCopy stops on one.
        this.recipeProgress({ stage: "Running the installer", done: 0, total: 0 });
        await this.wait(1, "setUpInstall");
        if (!live()) return;
        this.recipeProgress({ stage: "Copying files", done: 4, total: MOD_FILES.length });
        await this.wait(1, "setUpCopy");
        if (!live()) return;
        this.setRecipe({ ...readyView(), folder: this.recipeView.folder });
        await this.wait(1, "setUp");
        if (!live()) return;
      }
    } else if (site?.madeFrom === "settings" && !this.siteRoms.has(id) && !this.friendFiles.has(id)) {
      // finished-rom: a website game needs the ROM the website made with the player's settings file.
      return this.failStep("setUp", `Choose your ${title} ROM from ${site.siteName}: the .nes file the website gave you with your settings file.`, "chooseFile");
    } else if (site?.madeFrom === "patch") {
      // finished-rom: Mystic Quest's last step is the website's, so the checklist asks for the ROM it made.
      this.playView = sitePlay(title, site, player);
      this.emit({ kind: "play", value: this.playView });
      return this.failStep("setUp", `${title} needs one more thing before it can start.`, "checklist");
    } else if (game.joined && !this.friendFiles.has(id)) {
      // invited:
      return this.failStep("setUp", `${title} needs the file your friend's game made for you. Ask them for it, then choose it.`, "chooseFile");
    } else if (this.firstTime("startChecklist")) {
      this.playView = initialPlay(this.scenario, "/home/player/Downloads/AP_12345_P1_Bridge.apemerald");
      this.emit({ kind: "play", value: this.playView });
      return this.failStep("setUp", `${title} needs one more thing before it can start.`, "checklist");
    }
    // rom-onboarding: a ROM game's set-up stages. romNoRetroArch asks to download RetroArch first;
    // romDownloadFails fails that download. hold=raDownload, coreInstall or romPatch stops on a stage.
    if (!recipe && !game.joined) {
      // snes-sni: the SNI scenarios ask for SNI (romNoRetroArchNoSni also for RetroArch, in one question).
      const sniScenario = SNI_SCENARIOS.includes(this.scenario);
      const raScenario = this.scenario === "romNoRetroArch" || this.scenario === "romDownloadFails" || this.scenario === "romNoRetroArchNoSni";
      if (raScenario || sniScenario) {
        const retroarch = { version: "1.22.2", size: 232_801_022, folder: "/home/player/.local/share/pallago/retroarch" };
        const yes = await this.ask(sniScenario
          ? { kind: "installSni", version: "0.0.100", size: 17_314_935, folder: "/home/player/.local/share/pallago/sni", retroarch: raScenario ? retroarch : null }
          : { kind: "installRetroArch", ...retroarch });
        if (!live()) return;
        if (!yes) return this.stopStart();
        if (raScenario) {
          this.setStart({ ask: null, setup: { stage: "Downloading RetroArch 1.22.2", done: 97_517_568, total: 232_801_022 } });
          await this.wait(1, "raDownload");
          if (!live()) return;
          if (this.firstTime("romDownloadFails")) {
            this.setStart({ setup: null });
            return this.failStep("setUp", "pallago couldn't download RetroArch. Check your connection and try again.", "retry");
          }
          this.setStart({ setup: { stage: "Unpacking RetroArch", done: 0, total: 0 } });
          await this.wait(1, "raUnpack");
          if (!live()) return;
          // snes-sni: the SNES core is bsnes-mercury.
          this.setStart({ setup: { stage: sniScenario ? "Installing bsnes-mercury" : "Installing mGBA", done: 0, total: 0 } });
          await this.wait(1, "coreInstall");
          if (!live()) return;
        }
        if (sniScenario) {
          this.setStart({ ask: null, setup: { stage: "Downloading SNI 0.0.100", done: 6_291_456, total: 17_314_935 } });
          await this.wait(1, "sniDownload");
          if (!live()) return;
          if (this.firstTime("romSniDownloadFails")) {
            this.setStart({ setup: null });
            return this.failStep("setUp", "pallago couldn't download SNI. Check your connection and try again.", "retry");
          }
          this.setStart({ setup: { stage: "Unpacking SNI", done: 0, total: 0 } });
          await this.wait(1, "sniUnpack");
          if (!live()) return;
        }
      }
      this.setStart({ setup: { stage: "Patching your ROM", done: 0, total: 0 } });
      await this.wait(1, "romPatch");
      if (!live()) return;
      this.setStart({ setup: null });
    }
    this.setStep("setUp", { state: { kind: "done" } });

    // runfix-flow: the start ends here, ready; Launch game starts the game (launchGame).
    const server = game.joined || game.website ? "archipelago.gg:38281" : "127.0.0.1:38281";
    if (recipe) this.setStart({ inGame: { server, name: player, password: this.passwords.get(id) ?? "", note: NOTE } });
    this.savedGames = this.savedGames.map((g) => (g.id === id ? { ...g, playedMs: this.now() } : g));
    this.setStart({ ready: true, running: false });
  }

  // runfix-flow: the Launch step of a ready start. In startLaunchFails its first try fails; Try again goes on.
  private async launchGame(id: string) {
    this.record("gameLaunch", [id]);
    const view = this.startView;
    if (!view || view.gameId !== id || !view.ready) throw new Error("Start the game first.");
    if (view.running) throw new Error("pallago is already starting a game.");
    const game = this.savedGames.find((g) => g.id === id)!;
    const recipe = game.start.kind === "recipe";
    // A ROM game's refusal is up front; a PC game's fails its Launch step below, as the core does.
    if (!recipe && this.savedCopy(game).running) throw new Error("The game is already running.");
    const run = this.startRun;
    const live = () => this.startRun === run;
    this.setStart({ running: true });
    this.setStep("launch", { state: { kind: "running" } });
    await this.wait(2, "launch");
    if (!live()) return;
    if (recipe && this.recipeView.running) return this.failStep("launch", "The game is running. Close it first.", "launch");
    if (this.firstTime("startLaunchFails")) return this.failStep("launch", `${view.game} couldn't start.`, "launch");
    this.setStep("launch", { state: { kind: "done" } });
    if (recipe) this.setRecipe({ running: true });
    else {
      this.playingRun = id;
      this.playView ??= initialPlay(this.scenario, "/home/player/Downloads/AP_12345_P1_Bridge.apemerald");
      this.setPlay({ running: true, retroarchClosed: false });
    }
    this.setStart({ done: true, running: false });
  }
}

export function isPatchFile(path: string): boolean {
  const ext = /\.([^./\\]+)$/.exec(path)?.[1].toLowerCase() ?? "";
  return ext.startsWith("ap") && ext.length >= 4 && ext !== "apworld";
}

/** Port of `playerNameProblem` in Catalog.swift. */
export function playerNameProblem(name: string): string | null {
  const trimmed = name.trim();
  if (trimmed === "") return "Choose a player name.";
  if (name !== trimmed) return "A player name can't start or end with a space.";
  if ([...name].length > 16) return "A player name can be at most 16 characters.";
  if (name === "Archipelago") return "“Archipelago” is reserved. Choose another player name.";
  if (/[{}%]/.test(name)) return "A player name can't contain { } or %.";
  return null;
}

const GAME_FOR: Record<string, string> = { Mara: "A Link to the Past", Sam: "Super Metroid" };
// polish-setup: the longest names the setup screens must fit (scenario "longNames"). Archipelago caps a player
// name at 16 characters; this is one of its longest game names.
const LONG_NAME = "WWWWWWWWWWWWWWWW";
const LONG_GAME = "Yu-Gi-Oh! Ultimate Masters: World Championship Tournament 2006";
GAME_FOR[LONG_NAME] = LONG_GAME;

function initialPlay(scenario: string, path: string): PlayView {
  const unsupported = scenario === "unsupported";
  const patch: PatchInfo = {
    path,
    game: unsupported ? "A Link to the Past" : "Pokemon Emerald",
    playerName: "Bridge",
    server: scenario === "noServer" ? "" : "archipelago.gg:38281",
  };
  // polish-setup:
  if (scenario === "longNames") Object.assign(patch, { game: LONG_GAME, playerName: LONG_NAME });
  const ready = ["ready", "launchFails", "launch", "retroarchClosed"].includes(scenario);
  const checklist: ChecklistItem[] = unsupported
    ? [{ row: "unsupported", done: false, title: `pallago can't start ${patch.game} yet`, detail: "You can still join the room to follow your checks." }]
    : [
      ...(patch.server === "" ? [{ row: "roomAddress" as const, done: false, title: "Room address", detail: "Your host can tell you this, for example archipelago.gg:38281." }] : []),
      { row: "retroArch", done: ready, title: "RetroArch", detail: ready ? "Found" : "The emulator that runs the game. It's free." },
      { row: "core", done: ready, title: "mGBA for RetroArch", detail: ready ? "Installed" : "The part of RetroArch that plays Game Boy Advance games." },
      { row: "rom", done: ready, title: `Your ${patch.game} ROM`, detail: ready ? "Pokemon - Emerald Version (USA, Europe).gba" : "Your own copy of the game. pallago asks once and remembers it." },
    ];
  return { patch, checklist, canPlay: checklist.every((i) => i.done), steps: [], running: false, retroarchClosed: false, site: siteFor(patch.game) };
}

// finished-rom: the games whose ROM the player makes on a website, from their games/ files. Called, not a
// constant, for the same reason as romGames.
function siteFor(game: string): SiteStep | null {
  const files = import.meta.glob<{ game: string; finished_rom?: { site: string; made_from: "settings" | "patch"; about: string } }>(
    "../../../../../games/*.json", { eager: true, import: "default" });
  const finished = Object.values(files).find((g) => g.game === game)?.finished_rom;
  return finished ? { site: finished.site, siteName: new URL(finished.site).host, madeFrom: finished.made_from, about: finished.about } : null;
}

/** finished-rom: Mystic Quest's Play view at its ROM step: the ROM is the player's own, made on the website. */
function sitePlay(game: string, site: SiteStep, player: string): PlayView {
  return {
    patch: { path: `/home/player/.local/share/pallago/games/AP_48213207_P1_${player}.apmq`, game, playerName: player, server: "127.0.0.1:38281" },
    checklist: [{
      row: "rom", done: false, title: `Your ${game} ROM from ${site.siteName}`,
      detail: "On the website, choose your own ROM and this game's file, then Generate. Choose the ROM it gives you here.",
    }],
    canPlay: false, steps: [], running: false, retroarchClosed: false, site,
  };
}

const GAMES = [
  "A Hat in Time", "A Link to the Past", "A Short Hike", "Adventure", "APQuest", "Aquaria", "Blasphemous",
  "Bomb Rush Cyberfunk", "Bumper Stickers", "Castlevania - Circle of the Moon", "Castlevania 64",
  "Celeste (Open World)", "Celeste 64", "ChecksFinder", "Choo-Choo Charles", "Civilization VI", "Dark Souls III",
  "DLCQuest", "Donkey Kong Country 3", "DOOM 1993", "Factorio", "Hollow Knight", "Kingdom Hearts 2", "Minecraft",
  "Ocarina of Time", "Pokemon Emerald", "Pokemon Red and Blue", "Risk of Rain 2", "Stardew Valley", "Super Metroid",
  "Terraria", "The Messenger", "The Witness", "Timespinner", "Undertale",
];

const option = (o: Partial<GameOption> & Pick<GameOption, "key" | "name" | "type" | "default">): GameOption => ({
  description: "", choices: null, min: null, max: null, named: null, ...o,
});

const randomness = [
  { value: "vanilla", label: "Vanilla" }, { value: "shuffle", label: "Shuffle" },
  { value: "completely_random", label: "Completely Random" },
];

const EMERALD: OptionsLayout = {
  game: "Pokemon Emerald",
  common: [
    option({ key: "goal", name: "Goal", type: "choice", default: 0, description: "Determines what your goal is to consider the game beaten.\n\nChampion: Become the champion.",
      choices: [{ value: 0, label: "Champion" }, { value: 1, label: "Steven" }, { value: 2, label: "Norman" }, { value: 3, label: "Legendary Hunt" }] }),
    option({ key: "badges", name: "Randomize Badges", type: "choice", default: "completely_random", description: "Adds Badges to the pool.", choices: randomness }),
    option({ key: "hms", name: "Randomize HMs", type: "choice", default: "completely_random", description: "Adds HMs to the pool.", choices: randomness }),
    option({ key: "key_items", name: "Randomize Key Items", type: "toggle", default: false, description: "Adds most key items to the pool." }),
    option({ key: "bikes", name: "Randomize Bikes", type: "toggle", default: false, description: "Adds the mach bike and acro bike to the pool." }),
    option({ key: "level_scaling", name: "Exp Modifier", type: "range", default: 100, min: 0, max: 400, description: "Multiplies gained experience by a percentage." ,
      named: [{ value: 100, label: "normal" }, { value: 200, label: "double" }] }),
    option({ key: "trainer_name", name: "Trainer Name", type: "text", default: "", description: "Your name in the game. Leave blank to use your player name.",
      choices: [{ value: "BRENDAN", label: "BRENDAN" }, { value: "MAY", label: "MAY" }] }),
  ],
  more: [
    { name: "Item & Location Options", collapsed: false, options: [
      option({ key: "rods", name: "Randomize Fishing Rods", type: "toggle", default: false, description: "Adds fishing rods to the pool." }),
      option({ key: "overworld_items", name: "Overworld Items", type: "toggle", default: true, description: "Adds items you find on the ground to the pool." }),
      // options:
      option({ key: "start_inventory", name: "Start Inventory", type: "dict", default: {}, max: 10000,
        description: "Start with the specified amount of these items. Example: {Bomb: 1, Arrow: 3}",
        keys: ["Acro Bike", "Antidote", "Awakening", "Escape Rope", "Full Heal", "Great Ball", "Hyper Potion", "Mach Bike",
          "Max Potion", "Max Repel", "Old Rod", "Poke Ball", "Potion", "Rare Candy", "Repel", "Super Potion", "Ultra Ball"] }),
      option({ key: "exclude_locations", name: "Excluded Locations", type: "set", default: [],
        description: "Prevent these locations from having an important item.",
        keys: ["Badges", "Berry Trees", "HMs", "Route 101", "Route 102", "Route 103", "Route 104", "Route 110",
          "Petalburg Woods", "Rusturf Tunnel", "Granite Cave", "Meteor Falls", "Mt. Chimney", "Mirage Tower"] }),
    ] },
    { name: "Game Options", collapsed: true, options: [
      option({ key: "progression_balancing", name: "Progression Balancing", type: "range", default: 50, min: 0, max: 99,
        description: "A system that can move progression earlier, to try and prevent the player from getting stuck.",
        named: [{ value: 0, label: "disabled" }, { value: 50, label: "normal" }, { value: 99, label: "extreme" }] }),
      option({ key: "accessibility", name: "Accessibility", type: "choice", default: "full", description: "Set rules for reachability of your items/locations.",
        choices: [{ value: "full", label: "Full" }, { value: "minimal", label: "Minimal" }] }),
      // options:
      option({ key: "remove_roadblocks", name: "Remove Roadblocks", type: "set", default: [],
        description: "Removes specific NPCs that normally stand in your way until certain events are completed.",
        keys: ["Lilycove City Wailmer", "Aqua Hideout Grunts", "Route 110 Aqua Grunts", "Route 112 Magma Grunts",
          "Route 119 Aqua Grunts", "Safari Zone Construction Workers", "Seafloor Cavern Aqua Grunt"] }),
      option({ key: "dexsanity_encounter_types", name: "Dexsanity Encounter Types", type: "set",
        default: ["Fishing", "Land", "Water"], description: "Determines which Dexsanity encounters are in logic.",
        keys: ["Land", "Water", "Fishing"] }),
    ] },
  ],
};

function genericLayout(game: string): OptionsLayout {
  return {
    game,
    common: [option({ key: "goal", name: "Goal", type: "choice", default: 0, description: "What you need to do to finish.", choices: [{ value: 0, label: "Default" }] })],
    more: [],
  };
}

// library: the games Archipelago patches a ROM for, as `catalog.py roms` lists them on the pinned version.
const LIBRARY_GAMES: [string, string][] = [
  ["A Link to the Past", ".aplttp"], ["Castlevania - Circle of the Moon", ".apcvcotm"], ["Castlevania 64", ".apcv64"],
  ["EarthBound", ".apeb"], ["Gauntlet Legends", ".apgl"], ["Kirby's Dream Land 3", ".apkdl3"],
  ["Links Awakening DX", ".apladx"], ["Lufia II Ancient Cave", ".apl2ac"], ["Mario & Luigi Superstar Saga", ".apmlss"],
  ["Mega Man 2", ".apmm2"], ["Mega Man 3", ".apmm3"], ["MegaMan Battle Network 3", ".apbn3"],
  ["Ocarina of Time", ".apz5"], ["Pokemon Emerald", ".apemerald"], ["Pokemon Red and Blue", ".apblue"], ["SMZ3", ".apsmz3"],
  ["Super Mario Land 2", ".apsml2"], ["Super Mario World", ".apsmw"], ["Super Metroid", ".apsm"],
  ["The Legend of Zelda", ".aptloz"], ["Yoshi's Island", ".apyi"], ["Yu-Gi-Oh! 2006", ".apygo06"],
  ["Zillion", ".apzl"],
  // game-info: games Archipelago has no ROM for, which pallago can't set up: no endings, so they are "Other games".
  ["Factorio", ""], ["Hollow Knight", ""], ["Terraria", ""],
];

// game-info: what the core adds to a game: Archipelago's own text, or pallago's override (SMZ3's title and text).
const GAME_INFO: Record<string, { title?: string; description: string }> = {
  "A Link to the Past": { description: "The Legend of Zelda: A Link to the Past is an action/adventure game. Take on the role of Link, a boy who is destined to save the land of Hyrule." },
  "Pokemon Emerald": { description: "Pokémon Emerald is the definitive Gen III Pokémon game and one of the most beloved in the franchise. Catch, train, and battle Pokémon, explore the Hoenn region and become the Pokémon champion!" },
  "Super Metroid": { description: "Super Metroid is the 2D action-adventure game in which Samus Aran explores the planet Zebes. This version randomizes item locations, the skills you need, and even the connections between the main areas." },
  "SMZ3": { title: "Super Metroid & A Link to the Past Crossover", description: "Joins Super Metroid and A Link to the Past into one game, with doors leading between them and both games' items shuffled together. It needs both ROMs." },
  "Zillion": { description: "Zillion is a metroidvania style game released in 1987 for the 8-bit Sega Master System. It's based on the anime Zillion (赤い光弾ジリオン, Akai Koudan Zillion)." },
  "Factorio": { description: "Factorio is a game about automation. You play as an engineer who has crash landed on the planet Nauvis. Build a factory, research new technologies, and become more efficient in your quest to build a rocket and return home." },
  "Hollow Knight": { description: "Beneath the fading town of Dirtmouth sleeps a vast, ancient kingdom. As the enigmatic Knight, you'll traverse the depths, unravel its mysteries and conquer its evils." },
};

// library-frontend: the console each game runs on, by the ROM's ending; any other name is "other".
const PLATFORM_OF: Record<string, Platform> = {
  "Final Fantasy": "nes", "Final Fantasy Mystic Quest": "snes",
  "A Link to the Past": "snes", "Castlevania - Circle of the Moon": "gba", "Castlevania 64": "n64",
  "EarthBound": "snes", "Gauntlet Legends": "n64", "Kirby's Dream Land 3": "snes",
  "Links Awakening DX": "gbc", "Lufia II Ancient Cave": "snes", "Mario & Luigi Superstar Saga": "gba",
  "Mega Man 2": "nes", "Mega Man 3": "nes", "MegaMan Battle Network 3": "gba",
  "Ocarina of Time": "n64", "Pokemon Emerald": "gba", "Pokemon Red and Blue": "gb", "SMZ3": "snes",
  "Super Mario Land 2": "gb", "Super Mario World": "snes", "Super Metroid": "snes",
  "The Legend of Zelda": "nes", "Yoshi's Island": "snes", "Yu-Gi-Oh! 2006": "gba",
  "Zillion": "sms",
};

// library-frontend: the generated covers' colours and the label printed at their top.
const ART: Partial<Record<Platform, { from: string; to: string; label: string }>> = {
  pc: { from: "#2f5d3a", to: "#7fb069", label: "PC" },
  nes: { from: "#5b1f1f", to: "#c0392b", label: "NES" },
  snes: { from: "#2c2a5e", to: "#7d6ed6", label: "SUPER NINTENDO" },
  n64: { from: "#1d4d2b", to: "#3fa34d", label: "NINTENDO 64" },
  gb: { from: "#3d4a1f", to: "#9bbc0f", label: "GAME BOY" },
  gbc: { from: "#4a1f5e", to: "#b45fd6", label: "GAME BOY COLOR" },
  gba: { from: "#1f3a5e", to: "#4f8fd6", label: "GAME BOY ADVANCE" },
  sms: { from: "#3a1f1f", to: "#d64f4f", label: "MASTER SYSTEM" },
};

// igdb-covers: community and "Other games" titles the prebuilt IGDB list covers; the rest keep the placeholder.
const IGDB_COVERS = new Set(["A Hat in Time", "Celeste 64", "Metal Gear Solid", "Hollow Knight", "Factorio"]);
const IGDB_STYLE = { from: "#3a2f4a", to: "#9a7fb5", label: "IGDB" };

/** A 300x400 cover: a gradient, the console at the top, the game's name on a white band at the bottom. */
function coverSvg(game: string, style: { from: string; to: string; label: string }): string {
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
  let lines = [game];
  if (game.length > 18) {
    // Split at the space nearest the middle, if there is one.
    const mid = game.length / 2;
    let best = -1;
    for (let i = 0; i < game.length; i++) if (game[i] === " " && (best < 0 || Math.abs(i - mid) < Math.abs(best - mid))) best = i;
    if (best >= 0) lines = [game.slice(0, best), game.slice(best + 1)];
  }
  const names = lines.map((line, i) => `<text x="150" y="${lines.length === 1 ? 346 : 325 + i * 26}" text-anchor="middle" font-family="sans-serif" font-weight="700" font-size="22" fill="#222">${esc(line)}</text>`).join("");
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 400">`
    + `<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${style.from}"/><stop offset="1" stop-color="${style.to}"/></linearGradient></defs>`
    + `<rect width="300" height="400" fill="url(#g)"/>`
    + `<text x="150" y="40" text-anchor="middle" font-family="sans-serif" font-size="16" letter-spacing="2" fill="#fff">${esc(style.label)}</text>`
    + `<rect x="18" y="300" width="264" height="76" rx="10" fill="#fff" opacity="0.92"/>`
    + names + `</svg>`;
}

// library-frontend: the 379 games `libraryLong` adds, names and states cycled so every kind shows.
function longGames(): LibraryGame[] {
  const words = ["Star Quest", "Dungeon Run", "Sky Racer", "Puzzle Tower", "Ghost Manor", "Robot Rally", "Ocean Dive", "Castle Siege"];
  const platforms: Platform[] = ["nes", "snes", "n64", "gb", "gbc", "gba"];
  return Array.from({ length: 379 }, (_, i) => {
    const n = i + 1;
    const name = `${words[i % words.length]} ${n}`;
    const rom: LibraryFile | null = n % 7 === 0 ? { path: `/home/player/ROMs/Long/${name}.rom`, entry: null, note: null } : null;
    return {
      name, title: name, description: "", checkable: true, rom, playReady: rom !== null, patch: null, patchFileEndings: [`.ap${platforms[i % platforms.length]}`],
      playSupported: n % 7 === 0 || n % 5 === 0, platform: platforms[i % platforms.length], parts: [], finishedRom: null,
    };
  });
}

// rom-games: the games pallago can start, from the same games/*.json files the app is built with. A function, not a
// constant: Playwright's specs import this module outside Vite, where import.meta.glob doesn't exist.
function romGames(): Set<string> {
  const files = import.meta.glob<{ game: string }>("../../../../../games/*.json", { eager: true, import: "default" });
  return new Set(Object.values(files).map((g) => g.game));
}
// snes-sni: the scenarios whose SNES start (Super Metroid) asks to download SNI; romNoRetroArchNoSni also asks for RetroArch.
const SNI_SCENARIOS = ["romNoSni", "romSniDownloadFails", "romNoRetroArchNoSni"];

// finished-rom: the two games made on a website, listed only by the libraryFinishedRom scenarios.
const FINISHED_ROM_GAMES: [string, string][] = [["Final Fantasy", ""], ["Final Fantasy Mystic Quest", ".apmq"]];

/** Scenarios: none (no folders), `libraryMixed`, `libraryPlay` (Emerald's patch remembered), `libraryUnrecognised`,
 *  `libraryOnePart` (libraryMixed without A Link to the Past's ROM, so SMZ3 has one of its two ROMs),
 *  `libraryArtFail` (libraryMixed, with no cover art), `libraryLong` (libraryMixed plus 379 more games, 400 in all). */
function initialLibrary(scenario: string): LibraryView {
  const listed = scenario.startsWith("libraryFinishedRom") ? [...LIBRARY_GAMES, ...FINISHED_ROM_GAMES] : LIBRARY_GAMES;
  const games: LibraryGame[] = listed.map(([name, ending]) => ({
    name, title: GAME_INFO[name]?.title ?? name, description: GAME_INFO[name]?.description ?? "",
    checkable: ending !== "", rom: null, playReady: false, patch: null, patchFileEndings: ending ? [ending] : [],
    playSupported: false,
    platform: PLATFORM_OF[name] ?? "other",   // library-frontend
    parts: [],
    finishedRom: siteFor(name),
  }));
  // rom-onboarding: the games in games/ can start, so none says "Not in pallago yet".
  const romGameNames = romGames();
  for (const g of games) if (romGameNames.has(g.name)) g.playSupported = true;
  const view: LibraryView = { folders: [], scanning: false, scanDone: 0, scanTotal: 0, games, error: null, unrecognised: [], unrecognisedCount: 0, steam: {} };
  if (!scenario.startsWith("library")) return view;
  const file = (path: string, entry: string | null = null, note: string | null = null): LibraryFile => ({ path, entry, note });
  const roms: Record<string, LibraryFile> = {
    "Pokemon Emerald": file("/home/player/ROMs/GBA/Pokemon - Emerald Version (USA, Europe).gba"),
    "A Link to the Past": file("/home/player/ROMs/SNES/Zelda no Densetsu - Kamigami no Triforce (Japan).sfc"),
    "Super Metroid": file("/Volumes/Backup/Games/SNES.zip", "Super Metroid (Japan, USA) (En,Ja).smc", "header removed"),
  };
  if (scenario === "libraryOnePart") delete roms["A Link to the Past"];
  view.folders = ["/home/player/ROMs", "/Volumes/Backup/Games"];
  for (const game of games) {
    game.rom = roms[game.name] ?? null;
    game.playReady = game.name === "Pokemon Emerald";
    if (game.playReady && scenario === "libraryPlay") game.patch = "/home/player/Downloads/AP_12345_P1_Bridge.apemerald";
  }
  // finished-rom: a website game is ready without a ROM here; its ROM is the one the player makes on the website.
  // finished-rom: startable, but never Ready: the player makes the ROM on the website.
  for (const g of games) if (g.finishedRom) Object.assign(g, { playSupported: true, playReady: false });
  // smz3: built from the two ROMs above; ready, with pallago's built ROM, once both are found.
  const smz3 = games.find((g) => g.name === "SMZ3")!;
  smz3.parts = [
    { label: "Super Metroid (Japan, USA)", rom: roms["Super Metroid"] ?? null },
    { label: "A Link to the Past (Japan 1.0)", rom: roms["A Link to the Past"] ?? null },
  ];
  if (smz3.parts.every((p) => p.rom)) {
    smz3.rom = file("/home/player/Library/Application Support/pallago/roms/3a177ba9879e3dd04fb623a219d175b2.sfc");
    smz3.playReady = true;
  }
  // library-frontend: Red and Blue is playable with no ROM here; Yu-Gi-Oh! 2006 has no checksum, so no file matches.
  games.find((g) => g.name === "Yu-Gi-Oh! 2006")!.checkable = false;
  const unrecognised = scenario === "libraryUnrecognised"
    ? Array.from({ length: 120 }, (_, i) => file(`/Volumes/Backup/Games/Unsorted/Homebrew ${String(i + 1).padStart(3, "0")}.gba`))
    : [file("/home/player/ROMs/SNES/Chrono Trigger (USA).sfc"), file("/Volumes/Backup/Games/SNES.zip", "Chrono Trigger (Japan).sfc")];
  view.unrecognised = unrecognised.slice(0, 100);
  view.unrecognisedCount = unrecognised.length;
  // pc-installed: librarySteam has Hollow Knight installed in Steam.
  if (scenario === "librarySteam") view.steam = { "Hollow Knight": "/home/player/.local/share/Steam/steamapps/common/Hollow Knight" };
  // library-frontend: libraryLong adds the generated games, kept in the same alphabetical order.
  if (scenario === "libraryLong") {
    games.push(...longGames());
    games.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
  }
  return view;
}

// community: a few worlds from the community list (github.com/silasary/apworlds), as Pallago would offer them.
const LISTED: ListedWorld[] = [
  { id: "ahit", game: "A Hat in Time", description: "Collect Time Pieces across five chapters while the items you need are scattered across the multiworld.", authors: ["CookieCat"], version: "2.1.2", repo: "CookieCat45/Archipelago-ahit", size: 412_311, installedVersion: null },
  { id: "celeste64", game: "Celeste 64", description: "Strawberries, dashes and the summit, shuffled with everyone else's items.", authors: ["PoryGone"], version: "1.3.1", repo: "PoryGone/Celeste64_AP", size: 39_120, installedVersion: null },
  { id: "hylics2", game: "Hylics 2", description: "", authors: ["TRPG"], version: "1.0.4", repo: "TRPG0/Hylics2AP", size: 64_202, installedVersion: null },
  { id: "mgs", game: "Metal Gear Solid", description: "Infiltrate Shadow Moses with your gear shuffled into the multiworld.", authors: ["SDMichaud"], version: "0.7.0", repo: "SDMichaud/Archipelago-MGS", size: 89_262, installedVersion: null },
  { id: "sburbelago", game: "SBURBelago", description: "Play your AP as a SBURB session, each player only has items for themselves and a single other person in a big circular chain.", authors: ["SephDB"], version: "2.1.0", repo: "SephDB/SBURBelago", size: 4015, installedVersion: null },
  { id: "timerifters", game: "Time Rifters", description: "", authors: ["Time Rifters Archipelago"], version: "1.0.13", repo: "johnny1754/TimeRifters-Archipelago", size: 34_020, installedVersion: null },
  { id: "tracker", game: "Universal Tracker", description: "", authors: ["qwint"], version: "0.2.34", repo: "qwint/APMinit", size: 61_300, installedVersion: null },
];
const AFTER_DARK = new Set(["mgs", "velvet"]);
const NON_GAMES = new Set(["tracker"]);

// community-library: libraryCommunity's extra 18+ game, and libraryHuge's 1,200 generated ones.
const VELVET: ListedWorld = { id: "velvet", game: "Velvet Nights", description: "A late-night dating sim.", authors: ["Rosa"], version: "0.4.0", repo: "rosa/velvet-ap", size: 52_000, installedVersion: null };
function hugeListing(): ListedWorld[] {
  const first = ["Crystal", "Shadow", "Iron", "Moon", "Ember", "Frost", "Golden", "Hollow", "Neon", "Silent"];
  const second = ["Caverns", "Odyssey", "Kingdom", "Drifters", "Garden", "Circuit", "Harbor", "Spire", "Tides", "Outpost"];
  return Array.from({ length: 1200 }, (_, i) => {
    const game = `${first[i % 10]} ${second[Math.floor(i / 10) % 10]} ${Math.floor(i / 100) + 1}`;
    return { id: `gen${i}`, game, description: `A community game, number ${i + 1}.`, authors: ["Generated"], version: "1.0.0", repo: `gen/world-${i}`, size: 40_000 + i, installedVersion: null };
  });
}
/** The community list a scenario starts with. */
export function listingFor(scenario: string): ListedWorld[] {
  if (scenario === "libraryHuge") return [...LISTED, ...hugeListing()].sort((a, b) => a.game.localeCompare(b.game));
  if (scenario.startsWith("libraryCommunity")) return [...LISTED, VELVET];
  return LISTED;
}

const world = (game: string, version: string | null): InstalledWorld => ({
  path: `/home/player/.local/share/Pallago/Archipelago/worlds/${game.toLowerCase().replace(/\W+/g, "_")}.apworld`,
  game, name: game, version, repo: null, fromFile: null, update: null, listId: null, error: null, unchecked: false,
});

function readyList(view: CommunityView, nowMs: number, all: ListedWorld[]): CommunityView["list"] {
  return { kind: "ready", worlds: listed(view, all), fetchedAt: Math.floor(nowMs / 1000), stale: false };
}

/** As the Rust side lists them: 18+ games and tools only when the player asked for them. */
function listed(view: CommunityView, all: ListedWorld[]): ListedWorld[] {
  return all.filter((w) => (view.showAfterDark || !AFTER_DARK.has(w.id)) && (view.showNonGames || !NON_GAMES.has(w.id)))
    .map((w) => ({ ...w, installedVersion: view.installed.find((i) => i.listId === w.id)?.version ?? null }));
}

function relist(view: CommunityView, all: ListedWorld[]): CommunityView["list"] {
  for (const w of view.installed) {
    const newest = all.find((l) => l.id === w.listId);
    // changed-world: a version whose changed file was skipped isn't offered as an update.
    const skipped = view.changed?.id === w.listId && view.changed?.version === newest?.version;
    w.update = newest && newest.version !== w.version && !skipped ? newest.version : null;
  }
  return view.list.kind === "ready" ? { ...view.list, worlds: listed(view, all) } : view.list;
}

/** Scenarios: `community` (nothing installed), `communityUpdate` (one with an update, one from a file),
 *  `communityError` (one Archipelago couldn't load, one set aside), `communityOffline` (the list fails).
 *  changed-world: `communityChanged` and `libraryCommunityChanged`, where SBURBelago 2.1.0's file was changed after it was listed.
 *  community-library: `libraryCommunity` (libraryMixed, an 18+ game more, one installed with an update, one from a file,
 *  and Time Rifters' install fails), `libraryCommunityOffline` (the same, the list fails), `libraryHuge` (1,200 more listed). */
export function initialCommunity(scenario: string): CommunityView {
  const installed: InstalledWorld[] = [];
  // community-library: one with an update and one from a file, which the helper lists among the official games too.
  if (scenario.startsWith("libraryCommunity")) {
    installed.push({ ...world("Celeste 64", "1.2.0"), repo: "PoryGone/Celeste64_AP", listId: "celeste64", update: "1.3.1" });
    installed.push({ ...world("Hylics 2", "1.0.4"), fromFile: "Hylics2.apworld" });
  }
  if (scenario === "communityUpdate") {
    installed.push({ ...world("Celeste 64", "1.2.0"), repo: "PoryGone/Celeste64_AP", listId: "celeste64", update: "1.3.1" });
    installed.push({ ...world("Hylics 2", "1.0.4"), fromFile: "Hylics2.apworld" });
  }
  if (scenario === "communityError") {
    installed.push({ ...world("Time Rifters", "1.0.2"), repo: "johnny1754/TimeRifters-Archipelago", listId: "timerifters", update: "1.0.13",
      error: "Could not load world WorldSource(path='timerifters.apworld', is_zip=True, relative=False):\nTraceback (most recent call last):\n  File \"worlds/__init__.py\", line 63, in load\n    importlib.import_module(f\".{self.name}\", \"worlds\")\nModuleNotFoundError: No module named 'worlds.timerifters.Options'" });
    installed.push({ ...world("broken", null), path: "/home/player/.local/share/Pallago/worlds-disabled/broken.apworld",
      error: "This isn't a valid game file. pallago moved it to /home/player/.local/share/Pallago/worlds-disabled/broken.apworld so your other games still load." });
  }
  const list: CommunityView["list"] = scenario === "communityOffline" || scenario === "libraryCommunityOffline"
    ? { kind: "failed", message: "Couldn't download the community list. Check your connection and try again." }
    : { kind: "loading" };
  return { installed, list: list, showAfterDark: false, showNonGames: false, busy: null, checking: false, changed: null };
}

// overlay:
const OVERLAY_PORT = 38291;

/** Scenarios: `overlayOn` (serving), `overlayPortInUse` (on, but port 38291 is taken); otherwise off. */
function initialOverlay(scenario: string): OverlayView {
  const on = scenario === "overlayOn" || scenario === "overlayPortInUse";
  const taken = scenario === "overlayPortInUse";
  return {
    on, running: on && !taken, port: OVERLAY_PORT, widgets: {}, recap: false, previewing: false,
    error: taken ? `Port ${OVERLAY_PORT} is already in use by another program. Pick another port, like ${OVERLAY_PORT + 1}.` : null,
  };
}

function fakeOverlayChannel() {
  return typeof BroadcastChannel === "undefined" ? null : new BroadcastChannel(FAKE_OVERLAY_CHANNEL);
}

// recipes: the Stardew Valley recipe. The default is a found game that is not set up yet.
const FOLDER = "/Users/player/Library/Application Support/Steam/steamapps/common/Stardew Valley/Stardew Valley.app";
const NOTE = "Create a new farm, then enter these on the character screen.";
const MOD_FILES = [
  "Contents/MacOS/Mods/StardewArchipelago/manifest.json",
  "Contents/MacOS/Mods/StardewArchipelago/StardewArchipelago.dll",
  "Contents/MacOS/Mods/StardewArchipelago/StardewArchipelagoInterfaces.dll",
  "Contents/MacOS/Mods/StardewArchipelago/Archipelago.MultiClient.Net.dll",
  "Contents/MacOS/Mods/StardewArchipelago/i18n/default.json",
  "Contents/MacOS/Mods/StardewArchipelago/IdTables/stardew_valley_location_table.json",
];
/** runfix-setup: new since setup but outside the folders the recipe owns, so Remove asks: a mod the player added. */
const LEFTOVERS = [
  "Contents/MacOS/Mods/",
  "Contents/MacOS/Mods/ContentPatcher/",
  "Contents/MacOS/Mods/ContentPatcher/ContentPatcher.dll",
  "Contents/MacOS/Mods/ContentPatcher/manifest.json",
];
const SMAPI_RUN = {
  program: "SMAPI.Installer", release: "SMAPI 4.5.2 (SMAPI-4.5.2-installer.zip)",
  args: ["--install", "--game-path", FOLDER + "/Contents/MacOS", "--no-prompt"],
};

// runfix-setup: on the real run (2026-12-13) these were left and needed a second prompt; the recipe owns their folders now.
const OWNED_ADDED = [
  "Contents/MacOS/Mods/ConsoleCommands/ConsoleCommands.dll",
  "Contents/MacOS/Mods/ConsoleCommands/manifest.json",
  "Contents/MacOS/Mods/SaveBackup/SaveBackup.dll",
  "Contents/MacOS/Mods/SaveBackup/manifest.json",
  "Contents/MacOS/Mods/StardewArchipelago/config.json",
  "Contents/MacOS/save-backups/2026-12-13 - SMAPI 4.5.2 with Stardew Valley 1.6.15.zip",
];
const OWNS = [
  "Contents/MacOS/Mods/ConsoleCommands", "Contents/MacOS/Mods/SaveBackup",
  "Contents/MacOS/Mods/StardewArchipelago", "Contents/MacOS/save-backups",
];
const OWNS_NOTE = "save-backups holds the copies of your saves that the mod loader makes as you play; they go too. Your saves themselves are kept elsewhere, and Remove setup doesn't touch them.";

const RECIPE_ID = "stardew-valley";
const known = (id: string) => {
  if (id !== RECIPE_ID) throw new Error("pallago has no recipe for that game.");
};

const baseRecipe = (): RecipeView => ({
  id: RECIPE_ID, game: "Stardew Valley", status: { kind: "found" }, folder: FOLDER, rows: [],
  address: "", slot: "", password: "", note: NOTE, manual: true, busy: null, error: null, running: false, setUp: false,
  leftovers: [],
  // runfix-setup:
  owns: OWNS, ownsNote: OWNS_NOTE, joined: false, progress: null,
});

/** Found, not set up: the default. `folder` is the game folder the player chose, if any. */
function foundView(folder = FOLDER, loaderDetail = "pallago installs it when you set up."): RecipeView {
  const rows: RecipeRow[] = [
    { kind: "folder", done: true, title: "Game folder", detail: folder },
    { kind: "loader", done: false, title: "Mod loader", detail: loaderDetail },
    { kind: "mod", done: false, title: "Archipelago mod", detail: "pallago downloads it and checks it when you set up." },
  ];
  return { ...baseRecipe(), folder, rows };
}

/** Set up and ready to play. */
function readyView(): RecipeView {
  return {
    ...baseRecipe(), status: { kind: "ready" }, setUp: true, address: "archipelago.gg:38281", slot: "Farmer",
    rows: [
      { kind: "folder", done: true, title: "Game folder", detail: FOLDER },
      { kind: "loader", done: true, title: "Mod loader", detail: "Installed by pallago" },
      { kind: "mod", done: true, title: "Archipelago mod", detail: "Downloaded, checked and installed" },
    ],
  };
}

/**
 * Scenarios: `recipeNotFound`, `recipeReady` (set up, pallago in no game of it), `recipeJoined` (set up, and in a
 * game of it), `recipeHosted` (set up, hosting a game of it but not in it), `recipeLeftovers` (opened again after a
 * Remove that left files), `recipeMismatch` and `recipeLoaderTooOld`; otherwise found.
 */
function initialRecipe(scenario: string): RecipeView {
  if (scenario === "recipeNotFound") {
    return {
      ...baseRecipe(), status: { kind: "notFound" }, folder: null,
      rows: [{ kind: "folder", done: false, title: "Game folder", detail: "pallago couldn't find Stardew Valley. Choose the folder it's installed in." }],
    };
  }
  if (scenario === "recipeReady") return readyView();
  if (scenario === "recipeJoined") return { ...readyView(), joined: true };
  if (scenario === "recipeHosted") return { ...readyView(), address: "localhost:38281", slot: "Farmer", password: "turnip" };
  if (scenario === "recipeLeftovers") return { ...foundView(), leftovers: [...LEFTOVERS] };
  if (scenario === "recipeMismatch") {
    return {
      ...baseRecipe(), folder: null, rows: [],
      status: { kind: "mismatch", message: "The recipe is for version 7.* of Archipelago's Stardew Valley world; this pallago has 8.0.1." },
    };
  }
  if (scenario === "recipeLoaderTooOld") {
    return foundView(FOLDER, "Yours is version 3.18.6, too old for the Archipelago mod. Update it yourself, then open this again.");
  }
  return foundView();
}

// twitch: the Twitch connection and predictions. Scenarios set the account and any open prediction.
const CONNECTED: Extract<TwitchAccount, { kind: "connected" }> = {
  kind: "connected", login: "bridgeplays", displayName: "BridgePlays", canPredict: true, needsReconnect: false,
};
const TWITCH_CODE = { userCode: "WDJB-MJHT", verificationUri: "https://www.twitch.tv/activate" };
const CONNECT_FAILED = "The code expired before you entered it. Connect again.";
const CANCELLED = "Cancelled: cancelled by the streamer";
const TWITCH_DEFAULT_SETTINGS: PredictionSettings = { windowSeconds: 90, gapSeconds: 120, checkCount: 10 };
const TWITCH_ORDER: TwitchQuestion[] = ["keyItemSoon", "nextCheck", "whoSends", "pace", "unstuck"];
const TWITCH_OUTCOMES: Record<TwitchQuestion, string[]> = {
  keyItemSoon: ["Yes", "No"],
  nextCheck: ["Key item", "Useful", "Filler", "Trap"],
  whoSends: ["Mara", "Sam", "Alex", "My own game"],
  pace: ["0–4", "5–9", "10–14", "15+"],
  unstuck: ["Under 5 min", "5 to 15 min", "Over 15 min"],
};
const TWITCH_RECENT: RecentPredictionView[] = [
  { question: "keyItemSoon", title: "Key item in my next 10 checks?", result: "Yes" },
  { question: "nextCheck", title: "What's in my next check?", result: "Cancelled: a check happened while the room was gone" },
  { question: "pace", title: "Checks in the next 15 minutes?", result: "5–9" },
];
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

/** The question as viewers see it; the key item question names the check count. */
function twitchText(question: TwitchQuestion, checkCount: number): Pick<TwitchQuestionView, "title" | "description"> {
  const text: Record<TwitchQuestion, Pick<TwitchQuestionView, "title" | "description">> = {
    keyItemSoon: {
      title: `Key item in my next ${checkCount} checks?`,
      description: `Yes if a key item reaches you within your next ${checkCount} checks.`,
    },
    nextCheck: { title: "What's in my next check?", description: "Settled by the item in the next location you check." },
    whoSends: { title: "Who sends my next key item?", description: "Settled by who sends your next key item." },
    pace: { title: "Checks in the next 15 minutes?", description: "Settled by how many checks you make in 15 minutes." },
    unstuck: { title: "How long until I'm unstuck?", description: "Settled when something becomes reachable again." },
  };
  return text[question];
}

/** Why a question can or can't start: an open prediction first, then the account, then the question's own rule. */
function twitchGate(view: TwitchView, question: TwitchQuestion): Pick<TwitchQuestionView, "canStart" | "whyNot"> {
  const blocked = (whyNot: string) => ({ canStart: false, whyNot });
  if (view.now) return blocked("A prediction is already running.");
  const { account } = view;
  if (account.kind === "notSetUp") return blocked("Twitch isn't set up in this build of pallago.");
  if (account.kind !== "connected") return blocked("Connect Twitch first.");
  if (!account.canPredict) return blocked("Twitch offers predictions only to Affiliates and Partners.");
  if (question === "unstuck") return blocked("Only while the stuck meter is full.");
  return { canStart: true, whyNot: null };
}

/** Recomputes every question's title, description and Start gate from the rest of the view. */
function refreshTwitch(view: TwitchView): TwitchView {
  const questions = view.questions.map((q) => ({
    ...q, ...twitchText(q.question, view.settings.checkCount), ...twitchGate(view, q.question),
  }));
  return { ...view, questions };
}

function openPrediction(view: TwitchView, question: TwitchQuestion, phase: PredictionPhase, progress: string): OpenPredictionView {
  return { question, title: twitchText(question, view.settings.checkCount).title, outcomes: TWITCH_OUTCOMES[question], phase, progress };
}

/** Scenarios: the account and predictions named `twitch…` below; any other scenario is disconnected. */
function initialTwitch(scenario: string): TwitchView {
  const view: TwitchView = {
    account: { kind: "disconnected" }, accountError: null, settings: { ...TWITCH_DEFAULT_SETTINGS }, paused: false,
    now: null, recent: [], notice: null,
    questions: TWITCH_ORDER.map((question) => ({ question, title: "", description: "", canStart: true, whyNot: null, auto: false })),
  };
  switch (scenario) {
    case "twitchNotSetUp": view.account = { kind: "notSetUp" }; break;
    case "twitchKeychain":
      view.account = { kind: "keychainUnavailable" };
      view.accountError = "pallago can't use this computer's keychain, so it can't keep a Twitch login.";
      break;
    case "twitchConnectFailed": view.accountError = CONNECT_FAILED; break;
    case "twitchWaiting": view.account = { kind: "waiting", ...TWITCH_CODE }; break;
    case "twitchConnected": view.account = CONNECTED; break;
    case "twitchNotAffiliate": view.account = { ...CONNECTED, canPredict: false }; break;
    case "twitchNeedsReconnect": view.account = { ...CONNECTED, needsReconnect: true }; break;
    case "twitchSignedOut":
      view.account = { kind: "signedOut" };
      view.accountError = "Twitch no longer accepts this login. Connect again.";
      break;
    case "twitchStarting":
      view.account = CONNECTED;
      view.now = openPrediction(view, "keyItemSoon", "starting", "Opening at Twitch…");
      break;
    case "twitchBetting":
      view.account = CONNECTED;
      view.now = openPrediction(view, "keyItemSoon", "betting", "Betting, 62 s left");
      break;
    case "twitchCounting":
      view.account = CONNECTED;
      view.now = openPrediction(view, "keyItemSoon", "counting", "4 of 10 checks, no key item yet");
      break;
    case "twitchEnding":
      view.account = CONNECTED;
      view.now = openPrediction(view, "keyItemSoon", "ending", "Settling: Yes");
      break;
    case "twitchWhoSends":
      view.account = CONNECTED;
      view.now = openPrediction(view, "whoSends", "counting", "Waiting for your next key item");
      break;
    case "twitchRecent": view.account = CONNECTED; view.recent = TWITCH_RECENT; break;
    case "twitchBusy": view.account = CONNECTED; view.notice = "Another prediction is already running."; break;
    case "twitchPaused":
      view.account = CONNECTED;
      view.paused = true;
      view.questions = view.questions.map((q) => ({ ...q, auto: q.question === "keyItemSoon" || q.question === "pace" }));
      break;
    default: break;
  }
  return refreshTwitch(view);
}

/** Every Twitch scenario, in the order the screen tests walk them. */
export const TWITCH_SCENARIOS = [
  "twitchNotSetUp", "twitchKeychain", "twitchDisconnected", "twitchConnectFailed", "twitchWaiting",
  "twitchConnected", "twitchNotAffiliate", "twitchNeedsReconnect", "twitchSignedOut",
  "twitchStarting", "twitchBetting", "twitchCounting", "twitchEnding", "twitchWhoSends",
  "twitchRecent", "twitchBusy", "twitchPaused",
];
// flows: the games pallago remembers, and the start that runs one.
// friends: the friend each file name stands for, and the game it plays.
const FRIEND_GAMES: Record<string, string> = { Mara: "A Link to the Past", Sam: "Pokemon Emerald", Bridge: "Pokemon Emerald" };

function initialGames(scenario: string, nowMs: number): SavedGame[] {
  const day = 24 * 60 * 60 * 1000;
  const bridge: SavedGame = {
    id: "g1", game: "Stardew Valley", start: { kind: "recipe", id: RECIPE_ID }, name: "Bridge", title: "Sleepy Lantern",
    createdMs: nowMs - 3 * day, playedMs: nowMs - day, done: 62, total: 480, starting: false, joined: false,
    friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false,
  };
  // invited: a game a friend runs, as Continue lists it.
  const friends: SavedGame = {
    id: "g5", game: "Stardew Valley", start: { kind: "recipe", id: RECIPE_ID }, name: "Bridge", title: "Merry Orchard",
    createdMs: nowMs - 2 * day, playedMs: nowMs - 2 * 60 * 60 * 1000, done: 30, total: 480, starting: false, joined: true,
    friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false,
  };
  // friends: one game with two friends in its "Who's in" list, still collecting.
  if (scenario === "friendsCollecting" || scenario === "friendsMissing" || scenario === "friendsNeedsRom" || scenario === "friendsNeedsRomUnlisted") {
    return [{
      id: "g1", game: "Stardew Valley", start: { kind: "recipe", id: RECIPE_ID }, name: "Ash", title: "Friday Crew",
      createdMs: nowMs - 3_600_000, playedMs: null, done: 0, total: 0,
      starting: false, joined: false,
      friends: [
        // rom-warning: A Link to the Past can't be shuffled without its ROM, which this computer lacks.
        // friendsNeedsRomUnlisted: the Library has no ROM for her game, so no ROM folder can help.
        { name: "Mara", game: "A Link to the Past", missing: false, needsRom: scenario.startsWith("friendsNeedsRom"), romAddable: scenario !== "friendsNeedsRomUnlisted" },
        // friends: Sam's kept file is gone, so the start sends the player back to Invite.
        { name: "Sam", game: "Pokemon Emerald", missing: scenario === "friendsMissing", needsRom: false, romAddable: true },
      ],
      collecting: true, website: false, finished: false, link: null, live: false, running: false,
    }];
  }
  if (scenario === "inviteGone") return [friends, bridge];
  if (scenario === "games" || scenario === "startFilesMissing") return [bridge];
  // runs: the Runs page's fixtures. Robin is the player; r1 is the run that is starting (runsAll).
  const runFriend = (name: string, game: string): Friend => ({ name, game, missing: false, needsRom: false, romAddable: true });
  const run = (o: Partial<SavedGame> & Pick<SavedGame, "id" | "game" | "title" | "createdMs">): SavedGame => ({
    start: { kind: "rom" }, name: "Robin", playedMs: null, done: 0, total: 0, starting: false, joined: false,
    friends: null, collecting: false, website: false, finished: false, link: null, live: false, running: false, ...o,
  });
  const siteLink = "https://archipelago.gg/room/aBcD123";
  const runList = [
    run({ id: "r1", game: "Stardew Valley", start: { kind: "recipe", id: RECIPE_ID }, title: "Sleepy Lantern", createdMs: nowMs - 3 * day, playedMs: nowMs - 3_600_000, done: 62, total: 480 }),
    run({ id: "r2", game: "Pokemon Emerald", title: "Rainy Day Run", createdMs: nowMs - 5 * day, playedMs: nowMs - 3 * day, done: 140, total: 391,
      friends: [runFriend("Mara", "A Link to the Past"), runFriend("Jo", "Super Metroid")], website: true, link: siteLink }),
    run({ id: "r3", game: "A Link to the Past", title: "Lucky Kettle", createdMs: nowMs - 5 * day, friends: [], collecting: true }),
    run({ id: "r4", game: "Zillion", title: "Calm River", createdMs: nowMs - 10 * day, playedMs: nowMs - 9 * day, done: 12, total: 100, joined: true }),
    run({ id: "r5", game: "Super Metroid", title: "Misty Pebble", createdMs: nowMs - 10 * day }),
    run({ id: "r6", game: "Stardew Valley", start: { kind: "recipe", id: RECIPE_ID }, title: "Friday Crew", createdMs: nowMs - 13 * day, playedMs: nowMs - 12 * day, done: 30, total: 480,
      friends: [runFriend("Mara", "A Link to the Past"), runFriend("Jo", "Super Metroid"), runFriend("Sam", "Pokemon Emerald"), runFriend("Kit", "Zillion")] }),
    run({ id: "r7", game: "Super Metroid", title: "Quiet Harbor", createdMs: nowMs - 20 * day, playedMs: nowMs - 14 * day, done: 91, total: 100, finished: true }),
  ];
  if (["runsAll", "runsDeleteFails", "runsLive", "runsReconnecting", "runsUnsaved", "runsPlaying"].includes(scenario)) return runList;
  if (scenario === "runsFinished") return runList.filter((g) => g.id === "r7");
  if (scenario === "runsFail") return runList.filter((g) => g.id === "r2" || g.id === "r7");
  if (scenario === "runsMany") {
    const games = ["Pokemon Emerald", "A Link to the Past", "Super Metroid", "Zillion"];
    return Array.from({ length: 40 }, (_, i) => run({ id: `m${i + 1}`, game: games[i % 4], title: `Run number ${i + 1}`,
      createdMs: nowMs - (i + 2) * day, playedMs: nowMs - (i + 1) * day, done: i + 1, total: 100 }));
  }
  // A big list with both tabs and a live run (r1, connected in the constructor), for the page's fullest row.
  if (scenario === "runsBig") {
    return [...runList.slice(0, 1), ...Array.from({ length: 240 }, (_, i) => run({ id: `b${i + 1}`, game: "Zillion", title: `Run number ${i + 1}`,
      createdMs: nowMs - (i + 2) * day, playedMs: nowMs - (i + 1) * day, done: i % 100, total: 100, finished: i % 2 === 1 }))];
  }
  if (scenario === "runsLong" || scenario === "runsLiveLong") {
    const longFriend = (last: string) => runFriend("W".repeat(15) + last, "A Link to the Past");
    return [
      run({ id: "l1", game: "Yu-Gi-Oh! Ultimate Masters: World Championship Tournament 2006", name: "W".repeat(16), title: "W".repeat(40),
        createdMs: nowMs - 20 * day, playedMs: nowMs - 3 * day, done: 11940, total: 12480,
        friends: [longFriend("A"), longFriend("B"), longFriend("C")], website: true, link: siteLink }),
      run({ id: "l2", game: "Yu-Gi-Oh! Ultimate Masters: World Championship Tournament 2006", title: "quiet harbor lantern kettle pebble brook",
        createdMs: nowMs - 30 * day, playedMs: nowMs - 2 * day, done: 100, total: 100, finished: true }),
    ];
  }
  return [];
}

/** What the fake names a run when the player gives no name. */
const GENERATED_TITLES = ["Breezy Meadow", "Golden Acorn", "Misty Pebble", "Jolly Compass", "Cozy Teapot"];

const INVITE_NOT_A_LINK = "That doesn't look like a link. It looks like https://archipelago.gg/… or archipelago.gg:38281.";

function freshStart(game: SavedGame): StartView {
  const recipe = game.start.kind === "recipe";
  const waiting: StepState = { kind: "waiting" };
  const step = (s: StartStep, title: string, detail: string): StartStepView => ({ step: s, title, detail, state: waiting, fix: null });
  const title = game.game || "your game";
  const steps = [
    step("shuffle", "Shuffling your game", "Deciding where every item is hidden"),
    step("room", "Getting your game online", game.friends !== null && game.website ? "On archipelago.gg, a community website." : "On this computer. Nothing to sign up for."),
    step("setUp", `Setting up ${title}`, recipe
      ? `Adding what ${title} needs to connect. Remove setup puts it all back.`
      : game.game ? "Checking RetroArch, its core and your ROM" : "pallago checks what it needs."),
    step("launch", `Launching ${title}`, "Starts when you press Launch game."),
  ];
  // invited: a joined game has no shuffle, and its first step joins the friend's game.
  if (game.joined) steps.splice(0, 2, step("room", "Joining your friend's game", `pallago connects you as ${game.name}.`));
  return { gameId: game.id, game: game.game, running: true, done: false, ask: null, details: null, inGame: null, steps, invite: null, friendFiles: [], ready: false, setup: null, site: siteFor(game.game) }; // rom-onboarding: setup
}
