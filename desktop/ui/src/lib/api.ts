// The contract between Pallago's screens and its Rust side. Wave 1 froze it; wave 2 (the app stream)
// extended it with the file-drop, focus, clipboard and reveal calls below. Change it only through
// the coordinator. Mirrors `desktop/crates/pallago-core/src/api.rs` field for field.
//
// Rust owns all state. Screens call `Backend` methods (Tauri commands of the same name in
// snake_case in wave 2) and render the snapshots that arrive as `PallagoEvent`s. A rejected
// promise carries one plain sentence, fit to show the player as is.

export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue };

// ---------- Events: whole snapshots, sent whenever the area changes ----------

export type PallagoEvent =
  | { kind: "session"; value: SessionView }
  | { kind: "host"; value: HostView }
  | { kind: "play"; value: PlayView }
  // library:
  | { kind: "library"; value: LibraryView }
  // community:
  | { kind: "community"; value: CommunityView }
  // overlay:
  | { kind: "overlay"; value: OverlayView }
  // recipes:
  | { kind: "recipe"; value: RecipeView }
  // polish:
  | { kind: "moment"; value: Moment }
  // twitch:
  | { kind: "twitch"; value: TwitchView }
  // flows:
  | { kind: "start"; value: StartView }
  // runfix-setup: setting a PC game up or removing it moved on.
  | { kind: "recipeProgress"; value: { id: string; progress: RecipeProgress } };

// ---------- Session and tracker ----------

export type ConnectionStatus =
  | { kind: "idle" }
  | { kind: "connecting" }
  | { kind: "connected" }
  | { kind: "reconnecting" }
  | { kind: "refused"; message: string };

/** `note` is "" when there is nothing to say yet. */
export type AvailabilityView = { kind: "off"; note: string } | { kind: "working" } | { kind: "ready" };

export type TrackerFilter = "available" | "all" | "left" | "done";

export interface CheckView {
  id: number;
  name: string;
  done: boolean;
  available: boolean;
  // chat:
  /** "Mara's Hookshot" when a hint names this unfound check as holding someone's item. */
  hint: string | null;
}

export interface RegionView {
  name: string;
  done: number;
  available: number;
  total: number;
  checks: CheckView[];
}

export type ActivityKind = "received" | "sent";

export interface ActivityView {
  id: number;
  kind: ActivityKind;
  item: string;
  otherPlayer: string;
  /** Unix time in milliseconds. */
  atMs: number;
  // polish:
  /** The item's class, so a key item's entry can be highlighted. */
  itemKind: ItemKind;
}

// polish:
/** Something worth celebrating that just happened, sent once. Never sent for items or a goal the
 * server re-sends after a reconnect, nor for a room that was already finished when opened. */
export type Moment =
  | { kind: "keyItem"; item: string; from: string; itemKind: ItemKind }
  /** Figures are the overlay's session statistics. */
  | { kind: "goal"; game: string; slotName: string; checks: number; total: number; itemsSent: number };

export interface SessionView {
  status: ConnectionStatus;
  room: string;
  game: string;
  slotName: string;
  doneCount: number;
  totalCount: number;
  finished: boolean;
  availability: AvailabilityView;
  filter: TrackerFilter;
  /** Already filtered by `filter`. */
  regions: RegionView[];
  /** Newest first, at most 200. */
  activity: ActivityView[];
  // chat:
  /** Oldest first, the newest 200. */
  chat: ChatMessageView[];
  /** Not found first. */
  hints: HintView[];
  /** Received items grouped by name: progression first, then useful, other and traps. */
  items: ItemGroupView[];
}

// chat:
export type ChatPartKind = "text" | "player" | "item" | "location";

export interface ChatPartView {
  text: string;
  kind: ChatPartKind;
}

export interface ChatMessageView {
  id: number;
  /** Archipelago's PrintJSON type ("Chat", "ItemSend", "Hint", ...), "" when absent. */
  kind: string;
  parts: ChatPartView[];
  /** Unix time in milliseconds. */
  atMs: number;
}

export interface HintView {
  item: string;
  location: string;
  /** The player the item belongs to. */
  receiver: string;
  /** The player whose world holds it. */
  finder: string;
  /** "" when the location has no entrance to name. */
  entrance: string;
  found: boolean;
  /** True when the item is this slot's; false when this slot holds it for someone else. */
  mine: boolean;
}

export type ItemKind = "progression" | "useful" | "other" | "trap";

export interface ItemGroupView {
  name: string;
  kind: ItemKind;
  count: number;
  /** Distinct senders, in the order they first sent it. */
  senders: string[];
}

// ---------- Join and recent rooms ----------

export interface RoomPlayer {
  name: string;
  game: string;
}

export interface RoomLookup {
  /** What `join` takes: the canonical room link, or a host:port address. */
  target: string;
  /** The host:port the client connects to, shown on Join as "Room: …". */
  address: string;
  /** null for a bare address, whose players can't be listed. */
  players: RoomPlayer[] | null;
}

export interface RecentRoom {
  target: string;
  name: string;
  game: string;
}

// ---------- Player file ----------

export type OptionKind = "toggle" | "choice" | "range" | "text"
  // options:
  | "list" | "set" | "dict";

export interface NamedValue {
  value: JsonValue;
  label: string;
}

export interface GameOption {
  key: string;
  name: string;
  description: string;
  type: OptionKind;
  default: JsonValue;
  /** Choice: the values. Text: suggestions. */
  choices: NamedValue[] | null;
  min: number | null;
  max: number | null;
  /** Range: values with a name, such as "random". */
  named: NamedValue[] | null;
  // options:
  /** List, set and dict: the keys the game accepts. Dict also uses `min` and `max` for each count. */
  keys?: string[] | null;
}

export interface GameOptionGroup {
  name: string;
  collapsed: boolean;
  options: GameOption[];
}

/** `OptionLayout.split` from the Swift app: the common options first, the rest grouped. */
export interface OptionsLayout {
  game: string;
  common: GameOption[];
  more: GameOptionGroup[];
}

export interface PlayerFileDraft {
  name: string;
  /** Only options moved off their default. */
  changes: { [key: string]: JsonValue };
  savedTo: string | null;
}

// ---------- Host ----------

export interface HostPlayer {
  id: string;
  file: string;
  name: string;
  game: string;
}

/** website: archipelago.gg runs the game. thisComputer: "" means no password. */
export type HostRoute = { kind: "website" } | { kind: "thisComputer"; password: string };

export interface HostedGame {
  link: string;
  address: string;
  /** Where this computer's own client connects: pass it to `join`. */
  joinAddress: string;
  password: string | null;
  onThisComputer: boolean;
}

export type HostPhase =
  | { kind: "collecting" }
  | { kind: "reading" }
  | { kind: "creating"; message: string }
  | { kind: "hosted"; game: HostedGame }
  | { kind: "failed"; message: string; player: string | null };

export interface HostView {
  players: HostPlayer[];
  problems: string[];
  phase: HostPhase;
  busy: boolean;
}

// ---------- Play ----------

export interface PatchInfo {
  path: string;
  game: string;
  playerName: string;
  /** "" when the patch file names no server. */
  server: string;
}

export type ChecklistRow = "unsupported" | "roomAddress" | "retroArch" | "core" | "rom";

export interface ChecklistItem {
  row: ChecklistRow;
  done: boolean;
  title: string;
  detail: string;
}

export type StepState =
  | { kind: "waiting" }
  | { kind: "running" }
  | { kind: "done" }
  | { kind: "failed"; message: string };

export interface LaunchStepView {
  /** Patch, RetroArch, link, join: titles as the Swift app shows them. */
  title: string;
  state: StepState;
}

export interface PlayView {
  patch: PatchInfo;
  checklist: ChecklistItem[];
  canPlay: boolean;
  steps: LaunchStepView[];
  running: boolean;
  // play:
  /** The player closed RetroArch after the game was linked; Pallago stopped the link. */
  retroarchClosed: boolean;
  // finished-rom: the website that makes this game's ROM, when the game has one.
  site: SiteStep | null;
}

// finished-rom: a ROM game the player makes on a website. `site` is opened only when the player asks.
export interface SiteStep { site: string; siteName: string; madeFrom: "settings" | "patch"; about: string }
/** The two files the website gave the player: the ROM and their settings file (names for the screen). */
export interface SiteFiles { name: string; rom: string; settings: string }

// library:
// ---------- Library ----------

/** A ROM file in one of the player's folders, or an entry in a zip there. */
export interface LibraryFile {
  /** The file in the folder: the zip itself for a zip entry. */
  path: string;
  /** The entry's name inside the zip; null for a plain file. */
  entry: string | null;
  /** "header removed", "header converted" or "byte order fixed" when the ROM needed it. */
  note: string | null;
}

// library-frontend: the console a game runs on, for the cover and its label.
/** The console a game runs on, or PC. */
export type Platform = "pc" | "nes" | "snes" | "n64" | "gb" | "gbc" | "gba" | "sms" | "other";

/** One game Archipelago patches a ROM for. */
export interface LibraryGame {
  /** Archipelago's name for the game: the identifier everywhere. */
  name: string;
  /** What to show instead of `name`. */
  title: string;
  /** A short description of the game; empty when there is none. */
  description: string;
  /** False when Archipelago knows no checksum for its ROM, so no file can be matched. */
  checkable: boolean;
  /** Where the matched ROM came from; null for no ROM. */
  rom: LibraryFile | null;
  /** Play supports the game and its ROM is found. */
  playReady: boolean;
  /** The patch file last opened for this game, while it still exists. */
  patch: string | null;
  /** Like ".apemerald", for the patch picker. */
  patchFileEndings: string[];
  /** Play can start this game, ROM or not. */
  playSupported: boolean;
  // library-frontend:
  /** The console, from the ROM's file ending. */
  platform: Platform;
  // smz3:
  /** The ROMs pallago builds this game's ROM from, each found or not; empty for a one-ROM game. */
  parts: LibraryPart[];
  // finished-rom:
  /** The website that makes this game's ROM; null for games that need no website. */
  finishedRom: SiteStep | null;
}

// smz3:
/** One ROM a game's ROM is built from. */
export interface LibraryPart {
  /** Like "Super Metroid (Japan, USA)". */
  label: string;
  /** Where it was found; null while it is missing. */
  rom: LibraryFile | null;
}

/** Where a Library cover came from, for the detail view's credit. */
export type CoverSource = "libretro" | "steam" | "igdb";
export interface Cover { image: string; source: CoverSource }

export interface LibraryView {
  /** The ROM folders the player added, in the order added. */
  folders: string[];
  scanning: boolean;
  /** Files read so far and files to read in the scan; both 0 when not scanning or before the folders are listed. */
  scanDone: number;
  scanTotal: number;
  /** Alphabetical. Empty until the first scan has the game list. */
  games: LibraryGame[];
  /** Why the game list couldn't be had, shown in its place. */
  error: string | null;
  /** Files and zip entries with a ROM ending that match no game, at most 100. */
  unrecognised: LibraryFile[];
  /** All of them, counting those past the first 100. */
  unrecognisedCount: number;
  // pc-installed:
  /** Each PC game found installed in Steam, by Archipelago's name: the folder it is in. */
  steam: Record<string, string>;
}

// community:
// ---------- Community games ----------

/** An `.apworld` in Archipelago's worlds folder, or one Pallago set aside because it broke the others. */
export interface InstalledWorld {
  /** The file itself, for Remove. */
  path: string;
  game: string;
  /** Archipelago's name for the game once it loaded: the Library shows the game of that name as this
   *  community game, not an official one. Null until checked, or when it didn't load. */
  name: string | null;
  version: string | null;
  /** "owner/repo" on GitHub, for a world installed from the community list. */
  repo: string | null;
  /** The file it was installed from, for a world installed from a file. */
  fromFile: string | null;
  /** A newer version on the community list. */
  update: string | null;
  /** The community list's id, for Update. */
  listId: string | null;
  /** Why Archipelago didn't load it: a plain sentence, or Archipelago's own error. */
  error: string | null;
  /** Installed anyway after its file was changed, so not checked against the community list. */
  unchecked: boolean;
}

/** A world on the community list, at the version Pallago would install. */
export interface ListedWorld {
  id: string;
  game: string;
  description: string;
  authors: string[];
  version: string;
  /** "owner/repo" on GitHub. */
  repo: string;
  size: number;
  installedVersion: string | null;
}

export type CommunityList =
  | { kind: "loading" }
  /** `fetchedAt` is Unix seconds; `stale` means the download failed and this is the last copy. */
  | { kind: "ready"; worlds: ListedWorld[]; fetchedAt: number; stale: boolean }
  | { kind: "failed"; message: string };

export interface CommunityView {
  installed: InstalledWorld[];
  list: CommunityList;
  showAfterDark: boolean;
  showNonGames: boolean;
  /** The game being installed, while it downloads and installs. */
  busy: string | null;
  /** True while Archipelago is loading the installed worlds to see which work. */
  checking: boolean;
  /** The last install from the list found the newest file changed after it was listed. */
  changed: ChangedWorld | null;
}

/** A listed world whose file was changed after the community list recorded it, for the notice and for
 *  installing the changed file anyway. */
export interface ChangedWorld {
  id: string;
  game: string;
  /** The listed version whose file changed. */
  version: string;
  /** "owner/repo" on GitHub. */
  repo: string;
  /** What pallago downloaded: communityInstallChanged installs only a file with this SHA-256. */
  sha256: string;
  size: number;
  /** The older version installed instead, if one matched the list. */
  installed: string | null;
  /** One plain sentence saying what happened. */
  message: string;
}

/** What an `.apworld` file would install, for the confirmation. */
export interface PendingInstall {
  game: string;
  version: string | null;
  /** The file's name. */
  file: string;
  /** The installed version it replaces ("" when unknown), or null. */
  replaces: string | null;
  /** The file's SHA-256, which communityInstallFile checks, so what is installed is what was confirmed. */
  sha256: string;
}

// ---------- Commands ----------

/** Everything the screens can ask the Rust side for. Paths are absolute strings. */
export interface Backend {
  // Session and tracker. State arrives as the "session" event.
  session(): Promise<SessionView>;
  setTrackerFilter(filter: TrackerFilter): Promise<void>;

  // Join. `join` returns at once; progress and refusals arrive as the "session" event.
  lookUpRoom(input: string): Promise<RoomLookup>;
  join(target: string, name: string, password: string | null): Promise<void>;
  disconnect(): Promise<void>;
  recentRooms(): Promise<RecentRoom[]>;

  // Player file.
  catalogGames(): Promise<string[]>;
  gameOptions(game: string): Promise<OptionsLayout>;
  playerNameProblem(name: string): Promise<string | null>;
  playerFileDraft(game: string): Promise<PlayerFileDraft | null>;
  /** The file name to suggest in the save dialog. */
  playerFileName(game: string, name: string): Promise<string>;
  /** The YAML that savePlayerFile would write, for Copy. */
  playerFileYaml(game: string, name: string, values: { [key: string]: JsonValue }): Promise<string>;
  /** Writes the YAML to `path` and remembers the draft. `values` holds every option's value. */
  savePlayerFile(game: string, name: string, values: { [key: string]: JsonValue }, path: string): Promise<void>;

  // Host. State arrives as the "host" event.
  host(): Promise<HostView>;
  hostAdd(paths: string[]): Promise<void>;
  hostRemove(id: string): Promise<void>;
  hostCreate(route: HostRoute): Promise<void>;
  hostStop(): Promise<void>;
  hostReset(): Promise<void>;

  // Play. State arrives as the "play" event.
  isPatchFile(path: string): Promise<boolean>;
  playOpen(path: string): Promise<PlayView>;
  playChooseRetroarch(path: string): Promise<void>;
  playInstallCore(): Promise<void>;
  /** Opens RetroArch with no game, so the player can install the core by hand. */
  playOpenRetroarch(): Promise<void>;
  /** Finds RetroArch and the core again, then sends a "play" event. */
  playRefresh(): Promise<void>;
  playChooseRom(path: string): Promise<void>;
  playSetRoomAddress(address: string): Promise<void>;
  playStart(): Promise<void>;
  playStop(): Promise<void>;
  // play:
  /** The room's password for Play's client and join; "" for none. Kept in memory only. */
  playSetPassword(password: string): Promise<void>;

  // chat:
  /** Sends a chat line or a server command ("!hint ...") to the room. */
  say(text: string): Promise<void>;

  // library: State arrives as the "library" event.
  library(): Promise<LibraryView>;
  /** Remembers the folder, then rescans. */
  libraryAddFolder(path: string): Promise<void>;
  /** Forgets the folder and the ROMs remembered inside it, then rescans. */
  libraryRemoveFolder(path: string): Promise<void>;
  /** Scans the folders again. Asked while a scan runs, it resolves at once and that scan runs once more. */
  libraryRescan(): Promise<void>;
  // library-frontend:
  /** The cover for a game in the Library, as a data: URL and its source; null shows the fallback tile. */
  libraryArt(game: string): Promise<Cover | null>;

  // community: State also arrives as the "community" event.
  /** Starts loading the community list and checking the installed worlds when not done yet. */
  community(): Promise<CommunityView>;
  /** Downloads the community list again. */
  communityRetry(): Promise<CommunityView>;
  /** Reads an `.apworld` file for the confirmation; installs nothing. */
  communityInspectFile(path: string): Promise<PendingInstall>;
  /** Installs the file once the player has confirmed; refused when it no longer has this SHA-256. */
  communityInstallFile(path: string, sha256: string): Promise<CommunityView>;
  /** Downloads and installs the listed world (or its update) once the player has confirmed. */
  communityInstall(id: string): Promise<CommunityView>;
  /** Installs a listed version whose file changed after it was listed, once the player has confirmed;
   *  refused unless the download still has this SHA-256 (ChangedWorld.sha256). */
  communityInstallChanged(id: string, version: string, sha256: string): Promise<CommunityView>;
  /** Deletes an installed world, or one Pallago set aside. */
  communityRemove(path: string): Promise<CommunityView>;
  communityShowAfterDark(on: boolean): Promise<CommunityView>;
  /** Shows or hides listed worlds that aren't games; installed ones always show. */
  communityShowNonGames(on: boolean): Promise<CommunityView>;
  /** An `.apworld` file, which the Community screen installs. */
  isWorldFile(path: string): Promise<boolean>;

  // overlay: State also arrives as the "overlay" event.
  overlay(): Promise<OverlayView>;
  /** Turns the overlay's server on or off on `port`, and saves both. A port that can't be opened leaves it off, with `error` saying why. */
  overlaySet(on: boolean, port: number): Promise<OverlayView>;
  /** Saves one widget's theme and options; `widget` is cards, map, stuck or recap. */
  overlaySetWidget(widget: string, settings: OverlayWidget): Promise<OverlayView>;
  /** Plays Preview's fake events through every open widget page. Rejected while the server is off. */
  overlayPreview(): Promise<void>;
  overlayShowRecap(show: boolean): Promise<OverlayView>;
  /** Starts the session's statistics over from now. */
  overlayResetSession(): Promise<void>;
  // recipes: State also arrives as the "recipe" event.
  /** Every PC game Pallago has a recipe for, and how far each is set up. */
  recipes(): Promise<RecipeGame[]>;
  /** The set-up checklist, checked against the game folder again. Rejects for an unknown id. */
  recipeOpen(id: string): Promise<RecipeView>;
  /** Uses this folder for the game; rejects with a sentence if it doesn't hold the game. */
  recipeChooseFolder(id: string, path: string): Promise<RecipeView>;
  /** Downloads and checks what setup needs, and says what it will do; writes nothing. */
  recipePrepare(id: string): Promise<RecipePlan>;
  /** Sets the game up once the player has confirmed the plan. */
  recipeInstall(id: string): Promise<RecipeView>;
  /** Puts the game folder back as it was before setup. */
  recipeRemove(id: string): Promise<RecipeRemoval>;
  /** Starts the game, then joins Pallago's tracker to the same slot. `address` may be a room link. */
  recipePlay(id: string, address: string, slot: string, password: string): Promise<RecipeView>;
  /** Deletes what the last Remove left that wasn't there before setup, then compares the game folder again. */
  recipeDeleteLeftovers(id: string): Promise<RecipeRemoval>;
  /** Keeps what the last Remove left, and forgets the record of it. */
  recipeKeepLeftovers(id: string): Promise<RecipeView>;
  // twitch: State also arrives as the "twitch" event. Every method returns the view after the change.
  twitch(): Promise<TwitchView>;
  /** Asks Twitch for a code; the account is "waiting" until the streamer enters it. */
  twitchConnect(): Promise<TwitchView>;
  /** Stops waiting for the code. */
  twitchCancelConnect(): Promise<TwitchView>;
  /** Forgets the Twitch login. */
  twitchDisconnect(): Promise<TwitchView>;
  /** Opens one of the five questions as a prediction. Refused, with a notice, when it can't start. */
  twitchStart(question: TwitchQuestion): Promise<TwitchView>;
  /** Asks Twitch to settle the open prediction as cancelled. */
  twitchCancel(): Promise<TwitchView>;
  /** Turns auto-start on or off for one question. */
  twitchSetAuto(question: TwitchQuestion, on: boolean): Promise<TwitchView>;
  /** Saves the prediction settings, clamped to their ranges. */
  twitchSetSettings(settings: PredictionSettings): Promise<TwitchView>;
  /** Pauses or resumes auto-start. */
  twitchPause(paused: boolean): Promise<TwitchView>;

  // flows: State also arrives as the "start" event.
  /** The games pallago remembers, most recently played (else made) first. */
  games(): Promise<SavedGame[]>;
  /** The order the player chose for the Runs page. */
  runsSort(): Promise<RunsSort>;
  setRunsSort(sort: RunsSort): Promise<void>;
  /** Remembers a new game and starts it. `recipe` is the PC game's recipe id, null for a ROM game.
   *  `values` holds every option's value; {} means Archipelago's own defaults ("Recommended"). */
  gameNew(game: string, recipe: string | null, name: string, values: Record<string, JsonValue>, title?: string): Promise<SavedGame>;
  /** Starts or continues a remembered game and returns at once. Rejected while another game is starting. */
  gameStart(id: string): Promise<void>;
  /** Answers the start's question: true goes on, false stops the start. */
  gameAnswer(yes: boolean): Promise<void>;
  /** Stops the start that is running. A room it already started keeps running. */
  gameCancel(): Promise<void>;
  /** Forgets the game and deletes its folder. Rejected while it starts. */
  gameForget(id: string): Promise<void>;
  /** The start that is running, or the last one; null before the first. */
  gameStartView(): Promise<StartView | null>;
  /** Writes a copy of the game's settings file to `path`. */
  gameSaveSettings(id: string, path: string): Promise<void>;
  // runfix-flow: a ready start (the game is online and set up) is launched here; progress arrives as "start" events.
  /** Starts the game of a ready start. Rejected unless that start is ready and not running. */
  gameLaunch(id: string): Promise<void>;
  // invited: a game in a room someone else runs. State also arrives as the "start" event.
  /** "I was invited"'s look-up of a pasted link or address; its refusals are plain words. */
  inviteLookUp(input: string): Promise<RoomLookup>;
  /** Remembers a game someone else runs and starts it. `target` is `RoomLookup.target`; `game` the player's
   *  title, "" when a bare address listed no players. */
  gameJoin(target: string, name: string, game: string, title?: string): Promise<SavedGame>;
  /** Remembers and starts the game a friend's file is for; title, name and address come from the file. */
  gameJoinFile(path: string, title?: string): Promise<SavedGame>;
  /** Renames a remembered game. Trimmed, at most 40 characters; empty picks a new generated name. */
  gameRename(id: string, title: string): Promise<SavedGame>;
  /** Keeps the password for a joined game, then starts it again (the "password" fix). */
  gameSetPassword(id: string, password: string): Promise<void>;
  /** Keeps a copy of the friend's file for a joined game, then starts it again (the "chooseFile" fix). */
  gameAddFile(id: string, path: string): Promise<void>;
  // finished-rom: reads the two files the website gave the player; rejects with a plain sentence.
  siteFiles(game: string, paths: string[]): Promise<SiteFiles>;
  /** Remembers a game made on a website and starts it, like gameNew. */
  gameNewFromSite(game: string, rom: string, settings: string, friends: boolean, title?: string): Promise<SavedGame>;
  // friends:
  /** Remembers a new game to play with friends, without starting it. Same arguments as gameNew. */
  friendsNew(game: string, recipe: string | null, name: string, values: Record<string, JsonValue>, title?: string): Promise<SavedGame>;
  /** Checks a friend's file and adds them to the game's "Who's in"; rejects with a plain sentence. */
  friendsAdd(id: string, path: string): Promise<SavedGame>;
  /** Takes the friend called `name` out of the game. */
  friendsRemove(id: string, name: string): Promise<SavedGame>;
  /** Keeps where the game runs (true: archipelago.gg), then starts it as gameStart does. */
  friendsStart(id: string, website: boolean): Promise<void>;

  /** Subscribe to snapshots; returns an unsubscribe function. */
  onEvent(handler: (event: PallagoEvent) => void): () => void;
}

/** Files dragged over the window (paths may be empty while hovering), dropped on it, or taken away. */
export type FileDrop = { kind: "hover"; paths: string[] } | { kind: "drop"; paths: string[] } | { kind: "cancel" };

/** What only the window shell can do (Tauri's dialog, opener and clipboard plugins in wave 2). */
export interface Shell {
  /** null when the player cancels. */
  pickFiles(title: string, extensions: string[], multiple: boolean): Promise<string[] | null>;
  pickSavePath(title: string, suggestedName: string): Promise<string | null>;
  /** Opens an http(s) link in the default browser. */
  openLink(url: string): Promise<void>;
  /** Patch files opened from the file manager, including the one that launched the app. */
  onOpenFiles(handler: (paths: string[]) => void): () => void;
  /** Puts text on the clipboard. */
  copyText(text: string): Promise<void>;
  /** Shows the file selected in the file manager (Finder, Explorer, …). */
  showInFolder(path: string): Promise<void>;
  /** Files dragged onto the window, with full paths. Returns an unsubscribe function. */
  onFileDrop(handler: (drop: FileDrop) => void): () => void;
  /** The window became the active one again. Returns an unsubscribe function. */
  onWindowFocus(handler: () => void): () => void;
  /** Sets the native window title: the room name in a room, else "Pallago". A no-op in a browser. */
  setWindowTitle(title: string): Promise<void>;
  // library:
  /** null when the player cancels. */
  pickFolder(title: string): Promise<string | null>;
}

// overlay:
// ---------- Stream overlay ----------

/** One widget's choices on the Overlay screen: its theme and its options as URL parameter values. */
export interface OverlayWidget {
  /** A theme id; the screens fall back to a registered one. */
  theme: string;
  /** Option -> its URL value, for the options moved off their default. */
  options: Record<string, string>;
}

export interface OverlayView {
  /** The streamer's choice, saved in settings. */
  on: boolean;
  /** The server is serving on `port` now. */
  running: boolean;
  port: number;
  /** Why the server isn't running although `on` is: one plain sentence. */
  error: string | null;
  /** By widget (cards, map, stuck, recap); a missing one uses the defaults. */
  widgets: Record<string, OverlayWidget>;
  /** The recap card is showing. */
  recap: boolean;
  /** Preview's fake events are playing. */
  previewing: boolean;
}

// recipes:
// ---------- PC game recipes ----------

export type RecipeStatus =
  | { kind: "notFound" } | { kind: "found" } | { kind: "setUpAgain" } | { kind: "ready" }
  | { kind: "mismatch"; message: string } | { kind: "unsupported" };

export interface RecipeGame {
  id: string; game: string;
  /** What to show instead of `game`. */
  title: string;
  /** A short description of the game; empty when there is none. */
  description: string;
  status: RecipeStatus;
}

export interface RecipeRow { kind: "folder" | "loader" | "mod"; done: boolean; title: string; detail: string }

export interface RecipeView {
  id: string; game: string; status: RecipeStatus;
  /** The game folder, once found or chosen. */
  folder: string | null;
  rows: RecipeRow[];
  /** The room Play suggests (joined, hosted by Pallago, or last used); "" when none. */
  address: string; slot: string; password: string;
  /** What to do in the game with the room's details. */
  note: string;
  /** The player types the room's details into the game. */
  manual: boolean;
  /** Downloading, setting up or removing: a few words for the spinner. */
  busy: string | null;
  error: string | null;
  /** The game Play started is still running. */
  running: boolean;
  /** Pallago has a record of a setup here, so Remove setup is offered. */
  setUp: boolean;
  /** What the last Remove left that wasn't there before setup, until the player decides; folders end with "/". */
  leftovers: string[];
  // runfix-setup:
  /** Folders, relative to the game folder, whose files that weren't there before setup Remove setup deletes too. */
  owns: string[];
  /** What those folders hold, in plain words, for Remove setup's confirmation. */
  ownsNote: string;
  /** pallago is in a game of this title now, so Play can start it with that game's details. */
  joined: boolean;
  /** The stage running while `busy`; also sent as the "recipeProgress" event. */
  progress: RecipeProgress | null;
}

// runfix-setup:
/** What setting up or removing is doing. `total` is 0 when the stage can't be measured (an installer running). */
export interface RecipeProgress { stage: string; done: number; total: number }

export interface RecipeRunView { program: string; release: string; args: string[] }

export interface RecipePlan { folder: string; add: string[]; replace: string[]; runs: RecipeRunView[]; notes: string[] }

export interface RecipeLeft { path: string; why: string }

export interface RecipeRemoval {
  removed: string[]; restored: string[]; left: RecipeLeft[]; problem: string | null;
  /** The game folder was compared with how it was before setup, and nothing differs. */
  matches: boolean;
}

// twitch:
// ---------- Twitch connection and predictions ----------

/** The five ready-made questions. */
export type TwitchQuestion = "keyItemSoon" | "nextCheck" | "whoSends" | "pace" | "unstuck";

/** The streamer's prediction settings, saved in settings. */
export interface PredictionSettings {
  /** Betting window: 30 to 300 seconds, default 90. */
  windowSeconds: number;
  /** Auto-start's wait after a prediction ends: 0 to 1800 seconds, default 120. */
  gapSeconds: number;
  /** Checks for "Key item in my next N checks?": 3 to 30, default 10. */
  checkCount: number;
}

/** The Twitch account as the screen shows it. Never carries a token or a device code. */
export type TwitchAccount =
  /** This build has no Twitch client ID. */
  | { kind: "notSetUp" }
  /** The OS keychain can't be used, so pallago can't keep a login. */
  | { kind: "keychainUnavailable" }
  /** No account: Connect. */
  | { kind: "disconnected" }
  /** Waiting for the streamer to enter `userCode` at `verificationUri`. */
  | { kind: "waiting"; userCode: string; verificationUri: string }
  | {
    kind: "connected"; login: string; displayName: string;
    /** The channel is an Affiliate or Partner, so Twitch offers it predictions. */
    canPredict: boolean;
    /** This version needs permissions the login didn't grant: Reconnect. */
    needsReconnect: boolean;
  }
  /** Twitch no longer accepts the login: reconnect. */
  | { kind: "signedOut" };

export type PredictionPhase =
  /** pallago asked Twitch to open it. */
  | "starting"
  /** Viewers are betting; nothing in the room counts yet. */
  | "betting"
  /** Betting is locked; room events decide the outcome. */
  | "counting"
  /** pallago asked Twitch to settle or cancel it. */
  | "ending";

export interface TwitchQuestionView {
  question: TwitchQuestion;
  /** The question as viewers see it. */
  title: string;
  /** One line on how it is settled. */
  description: string;
  canStart: boolean;
  /** Why Start is disabled: one plain sentence. */
  whyNot: string | null;
  auto: boolean;
}

/** pallago's open prediction. */
export interface OpenPredictionView {
  question: TwitchQuestion;
  title: string;
  outcomes: string[];
  phase: PredictionPhase;
  /** What pallago is waiting for, e.g. "4 of 10 checks, no key item yet". */
  progress: string;
}

export interface RecentPredictionView {
  question: TwitchQuestion;
  title: string;
  /** How it ended: the winning outcome, or why it was cancelled. */
  result: string;
}

export interface TwitchView {
  account: TwitchAccount;
  /** The last account problem (a failed connect, an expired code): one plain sentence. */
  accountError: string | null;
  questions: TwitchQuestionView[];
  settings: PredictionSettings;
  /** Auto-start is paused. */
  paused: boolean;
  now: OpenPredictionView | null;
  /** The last ten, newest first. */
  recent: RecentPredictionView[];
  /** The last prediction problem, e.g. "Another prediction is already running.". */
  notice: string | null;
}

// flows:
// ---------- Games pallago remembers, and starting one ----------

/** How the local player's title starts. */
export type GameStart = { kind: "rom" } | { kind: "recipe"; id: string };

// friends:
/** A friend in a game set up here, as its "Who's in" list shows them. */
export interface Friend {
  name: string;
  game: string;
  /** Their kept file is gone from this computer: add it again, or remove them. */
  missing: boolean;
  /** rom-warning: their game can't be shuffled until pallago finds its ROM on this computer. */
  needsRom: boolean;
  /** rom-warning: their game is one of the Library's ROM games, so adding a ROM folder can find its ROM. */
  romAddable: boolean;
}

/** On this computer: the file one friend's game needs, pulled out of the shuffle. */
export interface FriendFile { name: string; path: string }

/** The order the Runs page lists its runs in: "recent" is last played, else made. */
export type RunsSort = "recent" | "progress" | "name" | "game";

/** One game pallago remembers, as Home's Continue lists it. */
export interface SavedGame {
  id: string;
  /** The title being played, like "Stardew Valley". */
  game: string;
  start: GameStart;
  /** The player's name in the game. */
  name: string;
  /** What the run is called, like "Sleepy Lantern"; the player can change it. */
  title: string;
  /** Unix time in milliseconds. */
  createdMs: number;
  /** When a start last reached the end; null until the first does. */
  playedMs: number | null;
  /** Checks done and in all, as the tracker last saw them; 0 of 0 before that. */
  done: number;
  total: number;
  /** A start is running for this game now. */
  starting: boolean;
  // invited:
  /** Someone else runs it: pallago joins it rather than hosting it. */
  joined: boolean;
  // friends:
  /** The friends of a game set up here; null for a game played alone or joined. */
  friends: Friend[] | null;
  /** Its players can still change: no one can have played it yet. It continues on the Invite screen. */
  collecting: boolean;
  /** It runs on archipelago.gg rather than this computer. */
  website: boolean;
  /** The run reached its goal at least once. */
  finished: boolean;
  /** The archipelago.gg link of a game pallago set up there; null before it opens there, and for every other run. */
  link: string | null;
  /** The tracker is connected (or reconnecting) to this run now. Never stored. */
  live: boolean;
  /** pallago started this run's game and it has not ended. A PC game is tracked per recipe, so only the live run can say so. Never stored. */
  running: boolean;
}

export type StartStep = "shuffle" | "room" | "setUp" | "launch";

/** The one action that fixes a failed step. */
export type StartFix = "retry" | "chooseFolder" | "checklist" | "forget"
  // invited:
  | "password" | "chooseFile"
  // friends: a friend's file is missing; back to Invite, where they are shown.
  // runfix-flow: the game's Launch step failed; fixed by gameLaunch.
  | "invite" | "launch";

export interface StartStepView {
  step: StartStep;
  title: string;
  /** One short line under the title; on a failed step, `state` carries the cause. */
  detail: string;
  state: StepState;
  /** Only on a failed step. */
  fix: StartFix | null;
}

/** A question the start waits on; `gameAnswer` answers it. */
// rom-onboarding: installRetroArch asks before pallago downloads RetroArch for a ROM game; size is in bytes.
export type StartAsk = { kind: "replace"; message: string } | { kind: "allow"; plan: RecipePlan } | { kind: "leave"; message: string }
  | { kind: "installRetroArch"; version: string; size: number; folder: string }
  // snes-sni: installSni asks before pallago downloads SNI for an SNES game; retroarch is set when RetroArch is missing too, so one question covers both. Sizes in bytes.
  | { kind: "installSni"; version: string; size: number; folder: string; retroarch: { version: string; size: number; folder: string } | null };

/** The Archipelago terms and values, shown only under Details. */
export interface GameDetails {
  address: string;
  slot: string;
  /** "" for none. */
  password: string;
  seed: string;
}

/** What the player types into a game that can't be connected for them. */
export interface InGameStep {
  server: string;
  name: string;
  /** "" for none. */
  password: string;
  note: string;
}

export interface StartView {
  gameId: string;
  game: string;
  /** shuffle, room, setUp and launch, in that order. */
  steps: StartStepView[];
  ask: StartAsk | null;
  /** The start is working or waiting on `ask`. */
  running: boolean;
  /** Every step is done and the tracker is in the game. */
  done: boolean;
  details: GameDetails | null;
  inGame: InGameStep | null;
  // friends:
  /** The one link to send everyone, once a game with friends is online. */
  invite: string | null;
  /** On this computer: the files to send the friends whose games need one. */
  friendFiles: FriendFile[];
  // runfix-flow:
  /** Online, set up and the tracker is in the game; gameLaunch starts it. Stays true after launch. */
  ready: boolean;
  // rom-onboarding: the ROM game's set-up stage while the set-up step runs, else null.
  setup: RecipeProgress | null;
  // finished-rom: the website that makes this game's ROM, when the game has one.
  site: SiteStep | null;
}
