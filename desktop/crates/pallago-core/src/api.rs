//! The contract between Pallago's Rust side and its screens. FROZEN for wave 1, and extended in
//! wave 2 by the app stream: change it only through the coordinator. `desktop/ui/src/lib/api.ts`
//! mirrors it field for field.
//!
//! Rust owns all state. Screens call `Backend` methods (Tauri commands of the same snake_case
//! name in wave 2) and render the snapshots that arrive as `Event`s. Every `Err(String)` is one
//! plain sentence, fit to show the player as is.

use crate::game_files::MadeFrom;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// ---------- Events: whole snapshots, sent whenever the area changes ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Event {
    Session(SessionView),
    Host(HostView),
    Play(PlayView),
    // library:
    Library(LibraryView),
    // community:
    Community(CommunityView),
    // overlay:
    Overlay(OverlayView),
    // recipes:
    Recipe(RecipeView),
    // polish:
    Moment(Moment),
    // twitch:
    Twitch(TwitchView),
    // flows:
    Start(StartView),
    // runfix-setup: setting a PC game up or removing it moved on; often, so it is small.
    RecipeProgress { id: String, progress: RecipeProgress },
}

pub trait EventSink: Send + Sync + 'static {
    fn emit(&self, event: Event);
}

// ---------- Session and tracker ----------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ConnectionStatus {
    Idle,
    Connecting,
    Connected,
    Reconnecting,
    Refused { message: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AvailabilityView {
    /// `note` is "" when there is nothing to say yet.
    Off { note: String },
    Working,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackerFilter {
    Available,
    All,
    Left,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckView {
    pub id: i64,
    pub name: String,
    pub done: bool,
    pub available: bool,
    // chat:
    /// "Mara's Hookshot" when a hint names this unfound check as holding someone's item.
    pub hint: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionView {
    pub name: String,
    pub done: usize,
    pub available: usize,
    pub total: usize,
    pub checks: Vec<CheckView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Received,
    Sent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityView {
    pub id: i64,
    pub kind: ActivityKind,
    pub item: String,
    pub other_player: String,
    /// Unix time in milliseconds.
    pub at_ms: i64,
    // polish:
    /// The item's class, so a key item's entry can be highlighted.
    pub item_kind: ItemKind,
}

// polish:
/// Something worth celebrating that just happened, sent once. Never sent for items or a goal the
/// server re-sends after a reconnect, nor for a room that was already finished when opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Moment {
    /// A progression item reached this slot.
    KeyItem { item: String, from: String, item_kind: ItemKind },
    /// This slot reached its goal while connected. Figures are the overlay's session statistics.
    Goal { game: String, slot_name: String, checks: usize, total: usize, items_sent: usize },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub status: ConnectionStatus,
    pub room: String,
    pub game: String,
    pub slot_name: String,
    pub done_count: usize,
    pub total_count: usize,
    pub finished: bool,
    pub availability: AvailabilityView,
    pub filter: TrackerFilter,
    /// Already filtered by `filter`.
    pub regions: Vec<RegionView>,
    /// Newest first, at most 200.
    pub activity: Vec<ActivityView>,
    // chat:
    /// Oldest first, the newest 200.
    pub chat: Vec<ChatMessageView>,
    /// Not found first.
    pub hints: Vec<HintView>,
    /// Received items grouped by name: progression first, then useful, other and traps.
    pub items: Vec<ItemGroupView>,
}

// chat:
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatPartKind {
    Text,
    Player,
    Item,
    Location,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPartView {
    pub text: String,
    pub kind: ChatPartKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageView {
    pub id: i64,
    /// Archipelago's PrintJSON type ("Chat", "ItemSend", "Hint", ...), "" when absent.
    pub kind: String,
    pub parts: Vec<ChatPartView>,
    /// Unix time in milliseconds.
    pub at_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HintView {
    pub item: String,
    pub location: String,
    /// The player the item belongs to.
    pub receiver: String,
    /// The player whose world holds it.
    pub finder: String,
    /// "" when the location has no entrance to name.
    pub entrance: String,
    pub found: bool,
    /// True when the item is this slot's; false when this slot holds it for someone else.
    pub mine: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Progression,
    Useful,
    Other,
    Trap,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemGroupView {
    pub name: String,
    pub kind: ItemKind,
    pub count: usize,
    /// Distinct senders, in the order they first sent it.
    pub senders: Vec<String>,
}

// ---------- Join and recent rooms ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomPlayer {
    pub name: String,
    pub game: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomLookup {
    /// What `join` takes: the canonical room link, or a host:port address.
    pub target: String,
    /// The host:port the client connects to, shown on Join as "Room: …".
    pub address: String,
    /// `None` for a bare address, whose players can't be listed.
    pub players: Option<Vec<RoomPlayer>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentRoom {
    pub target: String,
    pub name: String,
    pub game: String,
}

// ---------- Player file ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OptionKind {
    Toggle,
    Choice,
    Range,
    Text,
    // options:
    List,
    Set,
    Dict,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedValue {
    pub value: Value,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameOption {
    pub key: String,
    pub name: String,
    pub description: String,
    #[serde(rename = "type")]
    pub kind: OptionKind,
    pub default: Value,
    /// Choice: the values. Text: suggestions.
    pub choices: Option<Vec<NamedValue>>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// Range: values with a name, such as "random".
    pub named: Option<Vec<NamedValue>>,
    // options:
    /// List, set and dict: the keys the game accepts. Dict also uses `min` and `max` for each count.
    pub keys: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameOptionGroup {
    pub name: String,
    pub collapsed: bool,
    pub options: Vec<GameOption>,
}

/// `OptionLayout.split` from the former Swift app: the common options first, the rest grouped.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionsLayout {
    pub game: String,
    pub common: Vec<GameOption>,
    pub more: Vec<GameOptionGroup>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerFileDraft {
    pub name: String,
    /// Only options moved off their default.
    pub changes: Map<String, Value>,
    pub saved_to: Option<String>,
}

// ---------- Host ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPlayer {
    pub id: String,
    pub file: String,
    pub name: String,
    pub game: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HostRoute {
    /// archipelago.gg runs the game.
    Website,
    /// This computer runs it, reachable from the network. "" means no password.
    ThisComputer { password: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedGame {
    pub link: String,
    pub address: String,
    /// Where this computer's own client connects: pass it to `join`.
    pub join_address: String,
    pub password: Option<String>,
    pub on_this_computer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum HostPhase {
    Collecting,
    Reading,
    Creating { message: String },
    Hosted { game: HostedGame },
    Failed { message: String, player: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostView {
    pub players: Vec<HostPlayer>,
    pub problems: Vec<String>,
    pub phase: HostPhase,
    pub busy: bool,
}

// ---------- Play ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchInfo {
    pub path: String,
    pub game: String,
    pub player_name: String,
    /// "" when the patch file names no server.
    pub server: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChecklistRow {
    Unsupported,
    RoomAddress,
    RetroArch,
    Core,
    Rom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistItem {
    pub row: ChecklistRow,
    pub done: bool,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum StepState {
    Waiting,
    Running,
    Done,
    Failed { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchStepView {
    /// Patch, RetroArch, link, join: titles as the former Swift app showed them.
    pub title: String,
    pub state: StepState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayView {
    pub patch: PatchInfo,
    pub checklist: Vec<ChecklistItem>,
    pub can_play: bool,
    pub steps: Vec<LaunchStepView>,
    pub running: bool,
    // play:
    /// The player closed RetroArch after the game was linked; Pallago stopped the link.
    pub retroarch_closed: bool,
    // finished-rom:
    /// The game's website, when the game is finished there.
    pub site: Option<SiteStep>,
}

// finished-rom:
/// A game finished on its own website: what the checklist and Setup say about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteStep {
    /// The address the button opens, https only.
    pub site: String,
    /// The host, like "finalfantasyrandomizer.com".
    pub site_name: String,
    pub made_from: MadeFrom,
    pub about: String,
}

// finished-rom:
/// The two files the website gave back, as `helper/play.py site-files` names them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteFiles {
    /// The player's name in the game, read from the settings file.
    pub name: String,
    /// The ROM file's path, as given.
    pub rom: String,
    /// The settings file's path, as given.
    pub settings: String,
}

// library:
// ---------- Library ----------

/// A ROM file in one of the player's folders, or an entry in a zip there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryFile {
    /// The file in the folder: the zip itself for a zip entry.
    pub path: String,
    /// The entry's name inside the zip; None for a plain file.
    pub entry: Option<String>,
    /// "header removed", "header converted" or "byte order fixed" when the ROM needed it.
    pub note: Option<String>,
}

/// One game Archipelago patches a ROM for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryGame {
    /// Archipelago's name for the game: the identifier everywhere.
    pub name: String,
    /// What to show instead of `name`, when pallago has a plainer one.
    pub title: String,
    /// A short description of the game; empty when there is none.
    pub description: String,
    /// False when Archipelago knows no checksum for its ROM, so no file can be matched.
    pub checkable: bool,
    /// Where the matched ROM came from; None for no ROM.
    pub rom: Option<LibraryFile>,
    /// Play supports the game and its ROM is found.
    pub play_ready: bool,
    /// The patch file last opened for this game, while it still exists.
    pub patch: Option<String>,
    /// Like ".apemerald", for the patch picker.
    pub patch_file_endings: Vec<String>,
    /// Play can start this game (play_checklist `supported_game`), ROM or not.
    pub play_supported: bool,
    // library-frontend:
    /// The console, from the ROM's file ending.
    pub platform: Platform,
    // finished-rom:
    /// The game's website, when the game is finished there (then it needs no ROM in the player's folders).
    pub finished_rom: Option<SiteStep>,
    // smz3:
    /// The ROMs pallago builds this game's ROM from, each found or not; empty for a one-ROM game.
    pub parts: Vec<LibraryPart>,
}

// smz3:
/// One ROM a game's ROM is built from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPart {
    /// Like "Super Metroid (Japan, USA)".
    pub label: String,
    /// Where it was found; None while it is missing.
    pub rom: Option<LibraryFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    /// The ROM folders the player added, in the order added.
    pub folders: Vec<String>,
    pub scanning: bool,
    /// Files read so far and files to read in the scan; both 0 when not scanning or before the
    /// folders are listed.
    pub scan_done: usize,
    pub scan_total: usize,
    /// Alphabetical. Empty until the first scan has the game list.
    pub games: Vec<LibraryGame>,
    /// Why the game list couldn't be had, shown in its place.
    pub error: Option<String>,
    /// Files and zip entries with a ROM ending that match no game, at most 100.
    pub unrecognised: Vec<LibraryFile>,
    /// All of them, counting those past the first 100.
    pub unrecognised_count: usize,
    // pc-installed:
    /// Each PC game found installed in Steam, by Archipelago's name: the folder it is in.
    pub steam: std::collections::BTreeMap<String, String>,
}

// library-frontend:
/// A cover and where it came from, for the detail view's credit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cover {
    pub image: String, // a data: URL, as before
    pub source: CoverSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoverSource { Libretro, Steam, Igdb }

/// The console a game runs on, or PC; picks the Library shelf, the art source and the fallback tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform { Pc, Nes, Snes, N64, Gb, Gbc, Gba, Sms, Other }

// community:
// ---------- Community games ----------

/// An `.apworld` in Archipelago's worlds folder, or one Pallago set aside because it broke the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledWorld {
    /// The file itself, for Remove.
    pub path: String,
    pub game: String,
    /// Archipelago's name for the game, once it loaded: the Library shows the game of that name
    /// as this community game, not an official one. None until checked, or when it didn't load.
    pub name: Option<String>,
    pub version: Option<String>,
    /// "owner/repo" on GitHub, for a world installed from the community list.
    pub repo: Option<String>,
    /// The file it was installed from, for a world installed from a file.
    pub from_file: Option<String>,
    /// A newer version on the community list.
    pub update: Option<String>,
    /// The community list's id, for Update.
    pub list_id: Option<String>,
    /// Why Archipelago didn't load it: a plain sentence, or Archipelago's own error.
    pub error: Option<String>,
    /// Installed anyway after its file was changed, so not checked against the community list.
    pub unchecked: bool,
}

/// A world on the community list, at the version Pallago would install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedWorld {
    pub id: String,
    pub game: String,
    pub description: String,
    pub authors: Vec<String>,
    pub version: String,
    /// "owner/repo" on GitHub.
    pub repo: String,
    pub size: u64,
    pub installed_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CommunityList {
    Loading,
    /// `fetched_at` is Unix seconds; `stale` means the download failed and this is the last copy.
    Ready { worlds: Vec<ListedWorld>, fetched_at: u64, stale: bool },
    Failed { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityView {
    pub installed: Vec<InstalledWorld>,
    pub list: CommunityList,
    pub show_after_dark: bool,
    pub show_non_games: bool,
    /// The game being installed, while it downloads and installs.
    pub busy: Option<String>,
    /// True while Archipelago is loading the installed worlds to see which work.
    pub checking: bool,
    /// The last install from the list found the newest file changed after it was listed.
    pub changed: Option<ChangedWorld>,
}

/// A listed world whose file was changed after the community list recorded it, for the notice
/// and for installing the changed file anyway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedWorld {
    pub id: String,
    pub game: String,
    /// The listed version whose file changed.
    pub version: String,
    /// "owner/repo" on GitHub.
    pub repo: String,
    /// What pallago downloaded: `community_install_changed` installs only a file with this SHA-256.
    pub sha256: String,
    pub size: u64,
    /// The older version installed instead, if one matched the list.
    pub installed: Option<String>,
    /// One plain sentence saying what happened.
    pub message: String,
}

/// What an `.apworld` file would install, for the confirmation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInstall {
    pub game: String,
    pub version: Option<String>,
    /// The file's name.
    pub file: String,
    /// The installed version it replaces, if any.
    pub replaces: Option<String>,
    /// The file's SHA-256, which `community_install_file` checks, so what is installed is what was confirmed.
    pub sha256: String,
}

// ---------- Commands ----------

/// Everything the screens can ask for. Paths are absolute, as plain strings. File and folder
/// pickers are not here: the screens open them (`api.ts` `Shell`) and pass the chosen path in.
#[allow(async_fn_in_trait)]
pub trait Backend {
    // Session and tracker. State arrives as `Event::Session`.
    async fn session(&self) -> SessionView;
    async fn set_tracker_filter(&self, filter: TrackerFilter);

    // Join. `join` returns at once; progress and refusals arrive as `Event::Session`.
    async fn look_up_room(&self, input: String) -> Result<RoomLookup, String>;
    async fn join(&self, target: String, name: String, password: Option<String>);
    async fn disconnect(&self);
    async fn recent_rooms(&self) -> Vec<RecentRoom>;

    // Player file.
    async fn catalog_games(&self) -> Result<Vec<String>, String>;
    async fn game_options(&self, game: String) -> Result<OptionsLayout, String>;
    async fn player_name_problem(&self, name: String) -> Option<String>;
    async fn player_file_draft(&self, game: String) -> Option<PlayerFileDraft>;
    /// The file name to suggest in the save dialog.
    async fn player_file_name(&self, game: String, name: String) -> String;
    /// The YAML that `save_player_file` would write, for Copy. `values` holds every option's value.
    async fn player_file_yaml(&self, game: String, name: String, values: Map<String, Value>) -> Result<String, String>;
    /// Writes the YAML to `path` and remembers the draft. `values` holds every option's value.
    async fn save_player_file(
        &self,
        game: String,
        name: String,
        values: Map<String, Value>,
        path: String,
    ) -> Result<(), String>;

    // Host. State arrives as `Event::Host`.
    async fn host(&self) -> HostView;
    async fn host_add(&self, paths: Vec<String>);
    async fn host_remove(&self, id: String);
    async fn host_create(&self, route: HostRoute);
    async fn host_stop(&self);
    async fn host_reset(&self);

    // Play. State arrives as `Event::Play`.
    async fn is_patch_file(&self, path: String) -> bool;
    async fn play_open(&self, path: String) -> Result<PlayView, String>;
    async fn play_choose_retroarch(&self, path: String);
    async fn play_install_core(&self) -> Result<(), String>;
    /// Opens the RetroArch the checklist found, with no game, so the player can install the core by hand.
    async fn play_open_retroarch(&self) -> Result<(), String>;
    /// Finds RetroArch and the core again (the player may have just installed them), then sends `Event::Play`.
    async fn play_refresh(&self);
    async fn play_choose_rom(&self, path: String);
    async fn play_set_room_address(&self, address: String);
    async fn play_start(&self);
    async fn play_stop(&self);

    // play:
    /// The room's password for Play's client and join; "" for none. Kept in memory only.
    async fn play_set_password(&self, password: String);

    // chat:
    /// Sends a chat line or a server command ("!hint ...") to the room.
    async fn say(&self, text: String) -> Result<(), String>;

    // library: State arrives as `Event::Library`.
    async fn library(&self) -> LibraryView;
    /// Remembers the folder, then rescans.
    async fn library_add_folder(&self, path: String);
    /// Forgets the folder and the ROMs remembered inside it, then rescans.
    async fn library_remove_folder(&self, path: String);
    /// Scans the folders again. Asked while a scan runs, it returns at once and that scan runs once more.
    async fn library_rescan(&self);
    // library-frontend:
    /// The cover for a ROM or PC game in the Library, as a data: URL; None shows the fallback tile.
    async fn library_art(&self, game: String) -> Option<Cover>;

    // community: State also arrives as `Event::Community`.
    /// Starts loading the community list and checking the installed worlds when not done yet.
    async fn community(&self) -> CommunityView;
    /// Downloads the community list again.
    async fn community_retry(&self) -> CommunityView;
    /// Reads an `.apworld` file for the confirmation; installs nothing.
    async fn community_inspect_file(&self, path: String) -> Result<PendingInstall, String>;
    /// Installs the file once the player has confirmed.
    async fn community_install_file(&self, path: String, sha256: String) -> Result<CommunityView, String>;
    /// Downloads and installs the listed world (or its update) once the player has confirmed.
    async fn community_install(&self, id: String) -> Result<CommunityView, String>;
    /// Installs a listed version whose file was changed after it was listed, once the player has
    /// confirmed; only when the download's SHA-256 is still `sha256` (`ChangedWorld::sha256`).
    async fn community_install_changed(&self, id: String, version: String, sha256: String) -> Result<CommunityView, String>;
    /// Deletes an installed world, or one Pallago set aside; `path` is `InstalledWorld::path`.
    async fn community_remove(&self, path: String) -> Result<CommunityView, String>;
    async fn community_show_after_dark(&self, on: bool) -> CommunityView;
    /// Shows or hides listed worlds that aren't games; installed ones always show.
    async fn community_show_non_games(&self, on: bool) -> CommunityView;
    /// An `.apworld` file, which the Community screen installs.
    async fn is_world_file(&self, path: String) -> bool;

    // overlay: State also arrives as `Event::Overlay`.
    async fn overlay(&self) -> OverlayView;
    /// Turns the overlay's server on or off on `port`, and saves both. A port that can't be opened
    /// leaves it off, with `error` saying why.
    async fn overlay_set(&self, on: bool, port: u16) -> OverlayView;
    /// Saves one widget's theme and options; `widget` is cards, map, stuck or recap.
    async fn overlay_set_widget(&self, widget: String, settings: OverlayWidget) -> OverlayView;
    /// Plays Preview's fake events through every open widget page. Refused while the server is off.
    async fn overlay_preview(&self) -> Result<(), String>;
    async fn overlay_show_recap(&self, show: bool) -> OverlayView;
    /// Starts the session's statistics over from now.
    async fn overlay_reset_session(&self);

    // recipes: State also arrives as `Event::Recipe`.
    /// Every PC game Pallago has a recipe for, and how far each is set up.
    async fn recipes(&self) -> Vec<RecipeGame>;
    /// The set-up checklist, checked against the game folder again.
    async fn recipe_open(&self, id: String) -> Result<RecipeView, String>;
    /// Uses this folder for the game, if it holds the game.
    async fn recipe_choose_folder(&self, id: String, path: String) -> Result<RecipeView, String>;
    /// Downloads and checks what setup needs, and says what it will do; writes nothing.
    async fn recipe_prepare(&self, id: String) -> Result<RecipePlan, String>;
    /// Sets the game up once the player has confirmed the plan.
    async fn recipe_install(&self, id: String) -> Result<RecipeView, String>;
    /// Puts the game folder back as it was before setup.
    async fn recipe_remove(&self, id: String) -> Result<RecipeRemoval, String>;
    /// Starts the game, then joins Pallago's tracker to the same slot. `address` may be a room link.
    async fn recipe_play(&self, id: String, address: String, slot: String, password: String) -> Result<RecipeView, String>;
    /// Deletes what the last Remove left over that wasn't there before setup, then compares the
    /// game folder again.
    async fn recipe_delete_leftovers(&self, id: String) -> Result<RecipeRemoval, String>;
    /// Keeps what the last Remove left over, and forgets the record of it.
    async fn recipe_keep_leftovers(&self, id: String) -> Result<RecipeView, String>;

    // twitch: State also arrives as `Event::Twitch`. Every method returns the view after the change.
    async fn twitch(&self) -> TwitchView;
    /// Starts the device code login; the view then shows the code to enter at Twitch.
    async fn twitch_connect(&self) -> TwitchView;
    /// Stops waiting for the streamer to approve the login.
    async fn twitch_cancel_connect(&self) -> TwitchView;
    /// Cancels pallago's open prediction, revokes the token at Twitch (best effort) and forgets it.
    async fn twitch_disconnect(&self) -> TwitchView;
    /// Opens a prediction for this question now, if it fits the room and nothing is running.
    async fn twitch_start(&self, question: TwitchQuestion) -> TwitchView;
    /// Cancels pallago's open prediction, which refunds every viewer.
    async fn twitch_cancel(&self) -> TwitchView;
    async fn twitch_set_auto(&self, question: TwitchQuestion, on: bool) -> TwitchView;
    /// Saved; out-of-range values are clamped to the ranges on `PredictionSettings`.
    async fn twitch_set_settings(&self, settings: PredictionSettings) -> TwitchView;
    /// Pauses or resumes auto-start; never cancels the open prediction.
    async fn twitch_pause(&self, paused: bool) -> TwitchView;
    // flows: State also arrives as `Event::Start`.
    /// The games pallago remembers, most recently played (else made) first.
    async fn games(&self) -> Vec<SavedGame>;
    /// The order the player chose for the Runs page.
    async fn runs_sort(&self) -> RunsSort;
    async fn set_runs_sort(&self, sort: RunsSort);
    /// Remembers a new game and starts it, as `game_start` does. `title` names the run; `None` or empty generates one. `recipe` is the PC game's recipe
    /// id, `None` for a ROM game. `values` holds every option's value; empty means Archipelago's
    /// own defaults ("Recommended").
    async fn game_new(&self, game: String, recipe: Option<String>, name: String, values: Map<String, Value>, title: Option<String>) -> Result<SavedGame, String>;
    /// Starts or continues a remembered game and returns at once; progress arrives as
    /// `Event::Start`. Refused while another game is starting.
    async fn game_start(&self, id: String) -> Result<(), String>;
    /// Answers the start's question (`StartView::ask`): true goes on, false stops the start.
    async fn game_answer(&self, yes: bool);
    /// Stops the start that is running. A room it already started keeps running.
    async fn game_cancel(&self);
    /// Forgets the game and deletes its folder, stopping its room if it runs. Refused while it starts.
    async fn game_forget(&self, id: String) -> Result<(), String>;
    /// The start that is running, or the last one; `None` before the first.
    async fn game_start_view(&self) -> Option<StartView>;
    /// Writes a copy of the game's settings file to `path` (Details' "Save my settings file").
    async fn game_save_settings(&self, id: String, path: String) -> Result<(), String>;
    // invited: a game in a room someone else runs. State also arrives as `Event::Start`.
    /// "I was invited"'s look-up of a pasted link or address, its refusals in plain words.
    async fn invite_look_up(&self, input: String) -> Result<RoomLookup, String>;
    /// Remembers a game someone else runs and starts it, as `game_start` does. `target` is
    /// `RoomLookup::target`; `game` the player's title, "" when a bare address listed no players
    /// (the start learns it when the tracker joins).
    async fn game_join(&self, target: String, name: String, game: String, title: Option<String>) -> Result<SavedGame, String>;
    /// Remembers and starts the game a friend's file (a patch) is for; its title, name and address
    /// come from the file, which is copied into the game's folder.
    async fn game_join_file(&self, path: String, title: Option<String>) -> Result<SavedGame, String>;
    /// Renames a remembered game. The title is trimmed, at most 40 characters; empty picks a new generated one.
    async fn game_rename(&self, id: String, title: String) -> Result<SavedGame, String>;
    /// Keeps the password for a joined game, then starts it again (`StartFix::Password`).
    async fn game_set_password(&self, id: String, password: String) -> Result<(), String>;
    /// Keeps a copy of the friend's file for a joined ROM game, then starts it again (`StartFix::ChooseFile`).
    async fn game_add_file(&self, id: String, path: String) -> Result<(), String>;
    // finished-rom:
    /// Checks the two files the website gave back for `game` (the ROM and the settings file, in
    /// either order); refusals in plain words.
    async fn site_files(&self, game: String, paths: Vec<String>) -> Result<SiteFiles, String>;
    /// Remembers and starts a game made on its website: the ROM is used as it is, the settings file
    /// becomes the player's file. `friends` sets it up to play with friends, without starting it.
    async fn game_new_from_site(&self, game: String, rom: String, settings: String, friends: bool, title: Option<String>) -> Result<SavedGame, String>;
    // friends: a game set up here for friends. State also arrives as `Event::Start` once it starts.
    /// Remembers a new game to play with friends, without starting it. Arguments as `game_new`.
    async fn friends_new(&self, game: String, recipe: Option<String>, name: String, values: Map<String, Value>, title: Option<String>) -> Result<SavedGame, String>;
    /// Checks a friend's file with the existing inspect and adds them to "Who's in"; refusals in plain words.
    async fn friends_add(&self, id: String, path: String) -> Result<SavedGame, String>;
    /// Takes the friend called `name` out of the game and deletes their copied file.
    async fn friends_remove(&self, id: String, name: String) -> Result<SavedGame, String>;
    /// Keeps where the game runs (true: archipelago.gg), then starts it as `game_start` does.
    async fn friends_start(&self, id: String, website: bool) -> Result<(), String>;
    // runfix-flow:
    /// Starts the game of a ready start (`StartView::ready`) and returns at once; progress arrives as
    /// `Event::Start`. Joins the tracker only if it has left the game's room. Refused unless that game's start is ready, not running and not yet launched.
    async fn game_launch(&self, id: String) -> Result<(), String>;
}

// overlay:
// ---------- Stream overlay ----------

/// One widget's choices on the Overlay screen: its theme and its options as URL parameter values.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayWidget {
    /// A theme id; the screens fall back to a registered one.
    pub theme: String,
    /// Option -> its URL value, for the options moved off their default.
    pub options: std::collections::BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlayView {
    /// The streamer's choice, saved in settings.
    pub on: bool,
    /// The server is serving on `port` now.
    pub running: bool,
    pub port: u16,
    /// Why the server isn't running although `on` is: one plain sentence.
    pub error: Option<String>,
    /// By widget (cards, map, stuck, recap); a missing one uses the defaults.
    pub widgets: std::collections::BTreeMap<String, OverlayWidget>,
    /// The recap card is showing.
    pub recap: bool,
    /// Preview's fake events are playing.
    pub previewing: bool,
}

// recipes:
// ---------- PC game recipes ----------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RecipeStatus {
    /// Pallago didn't find the game; Choose folder.
    NotFound,
    /// Found and not set up.
    Found,
    /// Set up before, but something is missing now or the recipe changed.
    SetUpAgain,
    Ready,
    /// The recipe doesn't match this Pallago's Archipelago: one plain sentence why.
    Mismatch { message: String },
    /// The recipe has nothing for this OS.
    Unsupported,
}

/// A PC game in the Library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeGame {
    pub id: String,
    pub game: String,
    /// What to show instead of `game`.
    pub title: String,
    /// A short description of the game; empty when there is none.
    pub description: String,
    pub status: RecipeStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecipeRowKind {
    Folder,
    Loader,
    Mod,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRow {
    pub kind: RecipeRowKind,
    pub done: bool,
    pub title: String,
    pub detail: String,
}

/// The set-up and Play checklist for one PC game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeView {
    pub id: String,
    pub game: String,
    pub status: RecipeStatus,
    /// The game folder, once found or chosen.
    pub folder: Option<String>,
    pub rows: Vec<RecipeRow>,
    /// The room Play suggests: the one joined for this game, else the one Pallago hosts with a
    /// slot for it, else the last one; "" when none.
    pub address: String,
    pub slot: String,
    pub password: String,
    /// What to do in the game with the room's details.
    pub note: String,
    /// The player types the room's details into the game.
    pub manual: bool,
    /// Downloading, setting up or removing: a few words for the spinner.
    pub busy: Option<String>,
    /// The last thing that went wrong, as a plain sentence.
    pub error: Option<String>,
    /// The game Play started is still running.
    pub running: bool,
    /// Pallago has a record of a setup here, so Remove setup is offered.
    pub set_up: bool,
    /// What the last Remove left that wasn't there before setup, while the player hasn't said
    /// whether Pallago deletes it; folders end with '/'.
    pub leftovers: Vec<String>,
    // runfix-setup:
    /// Folders, relative to the game folder, whose files that weren't there before setup Remove
    /// setup deletes too.
    pub owns: Vec<String>,
    /// What those folders hold, in plain words, for Remove setup's confirmation.
    pub owns_note: String,
    /// pallago is in a game of this title now, so Play can start it with that game's details.
    pub joined: bool,
    /// The stage running while `busy`, also sent as `Event::RecipeProgress`.
    pub progress: Option<RecipeProgress>,
}

// runfix-setup:
/// What setting up or removing is doing: a stage in plain words and how far it is. `total` is 0
/// when the stage can't be measured (an installer program running), and the bar says so.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeProgress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
}

/// A program setup will run, as the confirmation shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRunView {
    pub program: String,
    /// The release it comes from.
    pub release: String,
    pub args: Vec<String>,
}

/// What setup will do, for the player to confirm.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipePlan {
    pub folder: String,
    /// Files Pallago adds and replaces, relative to the game folder.
    pub add: Vec<String>,
    pub replace: Vec<String>,
    /// Programs that will change the game folder; Pallago checks it afterwards.
    pub runs: Vec<RecipeRunView>,
    /// Plain sentences: a loader or mod already there that Pallago leaves alone.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeLeft {
    /// Relative to the game folder.
    pub path: String,
    pub why: String,
}

/// What Remove setup did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRemoval {
    pub removed: Vec<String>,
    pub restored: Vec<String>,
    /// What is still different from before setup, and why.
    pub left: Vec<RecipeLeft>,
    /// Why the undo program couldn't run, when it couldn't.
    pub problem: Option<String>,
    /// The game folder was compared with how it was before setup, and nothing differs.
    pub matches: bool,
}

// flows:
// ---------- Games pallago remembers, and starting one ----------

/// How the local player's title starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GameStart {
    /// Patched and played through RetroArch.
    Rom,
    /// Set up and started by its PC game recipe.
    Recipe { id: String },
}

/// The order the Runs page lists its runs in. The screens do the sorting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunsSort {
    /// Last played, else made; newest first.
    #[default]
    Recent,
    Progress,
    Name,
    Game,
}

/// One game pallago remembers (a multiworld, in Archipelago's words), as Home's Continue lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedGame {
    pub id: String,
    /// The title being played, like "Stardew Valley".
    pub game: String,
    pub start: GameStart,
    /// The player's name in the game.
    pub name: String,
    /// What the run is called, like "Sleepy Lantern"; the player can change it.
    pub title: String,
    /// Unix time in milliseconds.
    pub created_ms: i64,
    /// When a start last reached the end; `None` until the first does.
    pub played_ms: Option<i64>,
    /// Checks done and in all, as the tracker last saw them; 0 of 0 before that.
    pub done: usize,
    pub total: usize,
    /// A start is running for this game now.
    pub starting: bool,
    // invited:
    /// Someone else runs its room: pallago joins it rather than hosting it.
    pub joined: bool,
    // friends:
    /// The friends of a game set up here; `None` for a game played alone or joined.
    pub friends: Option<Vec<Friend>>,
    /// Its players can still change: no one can have played it yet. It continues on the Invite screen.
    pub collecting: bool,
    /// It runs on archipelago.gg rather than this computer.
    pub website: bool,
    /// The run reached its goal at least once.
    pub finished: bool,
    /// The archipelago.gg link of a game pallago set up there; null before it opens there, and for
    /// every other run.
    pub link: Option<String>,
    /// The tracker is connected (or reconnecting) to this run now. Never stored.
    pub live: bool,
    /// pallago started this run's game and it has not ended yet. A PC game is tracked per recipe, not per run, so only the live run can say so. Never stored.
    pub running: bool,
}

// friends:
/// A friend in a game set up here, as its "Who's in" list shows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Friend {
    pub name: String,
    pub game: String,
    /// Their kept file is gone from this computer: add it again, or remove them.
    pub missing: bool,
    /// rom-warning: their game can't be shuffled until pallago finds its ROM on this computer.
    pub needs_rom: bool,
    /// rom-warning: their game is one of the Library's ROM games, so adding a ROM folder can find its ROM.
    pub rom_addable: bool,
}

/// The file the shuffle made for a friend whose game needs one, when the game runs on this
/// computer. `path` is in the game's own folder, for "Show in folder".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendFile {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartStep {
    Shuffle,
    Room,
    SetUp,
    Launch,
}

/// The one action that fixes a failed step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartFix {
    /// `game_start` again.
    Retry,
    /// Choose the PC game's folder (`recipe_choose_folder`), then `game_start` again.
    ChooseFolder,
    /// Fix the ROM game's checklist (`Event::Play` and the `play_*` commands), then `game_start` again.
    Checklist,
    /// The game can't be started again (its files are gone): `game_forget` it.
    Forget,
    // invited:
    /// The friend's game needs a password: `game_set_password`.
    Password,
    /// A joined ROM game needs the file the friend sent: `game_add_file`.
    ChooseFile,
    // friends:
    /// A friend's file is missing: back to Invite, where they can be added again or removed.
    Invite,
    // runfix-flow:
    /// `game_launch` again.
    Launch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartStepView {
    pub step: StartStep,
    pub title: String,
    /// One short line under the title; on a failed step, `state` carries the cause.
    pub detail: String,
    pub state: StepState,
    /// Only on a failed step.
    pub fix: Option<StartFix>,
}

/// A question the start waits on; `game_answer` answers it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum StartAsk {
    /// Another game runs on this computer (or waits on the Host screen): stop it and go on?
    Replace { message: String },
    /// The tracker is connected to another game: leave it and go on?
    Leave { message: String },
    /// Setting the PC game up changes its folder: allow this plan?
    Allow { plan: RecipePlan },
    // rom-onboarding:
    /// No RetroArch on this computer: may pallago download the official build into `folder`?
    InstallRetroArch { version: String, size: u64, folder: String },
    // snes-sni: an SNES game needs SNI (and maybe RetroArch too): may pallago download them? One
    // question covers both when both are missing.
    InstallSni { version: String, size: u64, folder: String, retroarch: Option<RetroArchOffer> },
}

// snes-sni:
/// The RetroArch part of an `InstallSni` question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetroArchOffer {
    pub version: String,
    pub size: u64,
    pub folder: String,
}

/// The Archipelago terms and values, shown only under Details.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameDetails {
    /// host:port, what a client connects to.
    pub address: String,
    pub slot: String,
    /// "" for none.
    pub password: String,
    pub seed: String,
}

/// What the player types into a game that can't be connected for them (`connect.how: manual`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InGameStep {
    pub server: String,
    pub name: String,
    /// "" for none.
    pub password: String,
    /// The recipe's note, like "Create a new farm, then enter these on the character screen."
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartView {
    pub game_id: String,
    pub game: String,
    /// Shuffle, Room, SetUp and Launch, in that order; a joined game has no Shuffle.
    pub steps: Vec<StartStepView>,
    pub ask: Option<StartAsk>,
    /// The start is working or waiting on `ask`.
    pub running: bool,
    /// Every step is done and the tracker is in the game.
    pub done: bool,
    /// Once the game's room is up.
    pub details: Option<GameDetails>,
    /// Once launched, for a game the player connects by hand.
    pub in_game: Option<InGameStep>,
    // friends:
    /// The one link to send everyone, once a game with friends is online.
    pub invite: Option<String>,
    /// On this computer: the files to send the friends whose games need one.
    pub friend_files: Vec<FriendFile>,
    // runfix-flow:
    /// Online, set up and the tracker is in the game: `game_launch` starts it. Stays true after launch.
    pub ready: bool,
    // finished-rom:
    /// The game's website, when the game is finished there.
    pub site: Option<SiteStep>,
    // rom-onboarding:
    /// The ROM game's set-up stage while the set-up step runs, else None.
    pub setup: Option<RecipeProgress>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn moments_serialize_with_camel_case_fields() {
        let key = Event::Moment(Moment::KeyItem {
            item: "Surf".into(),
            from: "Mara".into(),
            item_kind: ItemKind::Progression,
        });
        assert_eq!(
            serde_json::to_value(&key).unwrap(),
            json!({"kind": "moment", "value": {"kind": "keyItem", "item": "Surf", "from": "Mara", "itemKind": "progression"}})
        );
        let goal = Event::Moment(Moment::Goal {
            game: "Pokemon Emerald".into(),
            slot_name: "Bridge".into(),
            checks: 3,
            total: 4,
            items_sent: 2,
        });
        assert_eq!(
            serde_json::to_value(&goal).unwrap(),
            json!({"kind": "moment", "value": {"kind": "goal", "game": "Pokemon Emerald", "slotName": "Bridge", "checks": 3, "total": 4, "itemsSent": 2}})
        );
    }

    // rom-onboarding:
    // snes-sni:
    #[test]
    fn install_sni_ask_serializes_with_and_without_retroarch() {
        let alone = StartAsk::InstallSni {
            version: "0.0.100".into(),
            size: 17_314_935,
            folder: "/data/sni".into(),
            retroarch: None,
        };
        assert_eq!(
            serde_json::to_value(&alone).unwrap(),
            json!({"kind": "installSni", "version": "0.0.100", "size": 17314935, "folder": "/data/sni", "retroarch": null})
        );
        let both = StartAsk::InstallSni {
            version: "0.0.100".into(),
            size: 17_314_935,
            folder: "/data/sni".into(),
            retroarch: Some(RetroArchOffer {
                version: "1.22.2".into(),
                size: 1,
                folder: "/data/retroarch".into(),
            }),
        };
        assert_eq!(
            serde_json::to_value(&both).unwrap()["retroarch"],
            json!({"version": "1.22.2", "size": 1, "folder": "/data/retroarch"})
        );
    }

    #[test]
    fn install_retroarch_ask_and_setup_stage_serialize() {
        let ask = StartAsk::InstallRetroArch {
            version: "1.22.2".into(),
            size: 179_361_448,
            folder: "/data/retroarch".into(),
        };
        assert_eq!(
            serde_json::to_value(&ask).unwrap(),
            json!({"kind": "installRetroArch", "version": "1.22.2", "size": 179361448, "folder": "/data/retroarch"})
        );
        let view = StartView {
            game_id: "g".into(),
            game: "Pokemon Emerald".into(),
            steps: Vec::new(),
            ask: None,
            running: true,
            done: false,
            details: None,
            in_game: None,
            invite: None,
            friend_files: Vec::new(),
            ready: false,
            setup: None,
            site: None,
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["setup"], Value::Null);
    }
}
// twitch:
// ---------- Twitch connection and predictions ----------

/// The five ready-made questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwitchQuestion {
    /// "Key item in my next 10 checks?"
    KeyItemSoon,
    /// "What's in my next check?"
    NextCheck,
    /// "Who sends my next key item?"
    WhoSends,
    /// "Checks in the next 15 minutes?"
    Pace,
    /// "How long until I'm unstuck?"
    Unstuck,
}

/// The streamer's prediction settings, saved in settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PredictionSettings {
    /// Betting window: 30 to 300 seconds, default 90.
    pub window_seconds: u32,
    /// Auto-start's wait after a prediction ends: 0 to 1800 seconds, default 120.
    pub gap_seconds: u32,
    /// Checks for "Key item in my next N checks?": 3 to 30, default 10.
    pub check_count: u32,
}

impl Default for PredictionSettings {
    fn default() -> Self {
        PredictionSettings { window_seconds: 90, gap_seconds: 120, check_count: 10 }
    }
}

/// The Twitch account as the screen shows it. Never carries a token or a device code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TwitchAccount {
    /// This build has no Twitch client ID.
    NotSetUp,
    /// The OS keychain can't be used, so pallago can't keep a login.
    KeychainUnavailable,
    /// No account: Connect.
    Disconnected,
    /// Waiting for the streamer to enter `user_code` at `verification_uri`.
    Waiting { user_code: String, verification_uri: String },
    Connected {
        login: String,
        display_name: String,
        /// The channel is an Affiliate or Partner, so Twitch offers it predictions.
        can_predict: bool,
        /// This version needs permissions the login didn't grant: Reconnect.
        needs_reconnect: bool,
    },
    /// Twitch no longer accepts the login: reconnect.
    SignedOut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PredictionPhase {
    /// pallago asked Twitch to open it.
    Starting,
    /// Viewers are betting; nothing in the room counts yet.
    Betting,
    /// Betting is locked; room events decide the outcome.
    Counting,
    /// pallago asked Twitch to settle or cancel it.
    Ending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwitchQuestionView {
    pub question: TwitchQuestion,
    /// The question as viewers see it.
    pub title: String,
    /// One line on how it is settled.
    pub description: String,
    pub can_start: bool,
    /// Why Start is disabled: one plain sentence.
    pub why_not: Option<String>,
    pub auto: bool,
}

/// pallago's open prediction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPredictionView {
    pub question: TwitchQuestion,
    pub title: String,
    pub outcomes: Vec<String>,
    pub phase: PredictionPhase,
    /// What pallago is waiting for, e.g. "4 of 10 checks, no key item yet".
    pub progress: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentPredictionView {
    pub question: TwitchQuestion,
    pub title: String,
    /// How it ended: the winning outcome, or why it was cancelled.
    pub result: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TwitchView {
    pub account: TwitchAccount,
    /// The last account problem (a failed connect, an expired code): one plain sentence.
    pub account_error: Option<String>,
    pub questions: Vec<TwitchQuestionView>,
    pub settings: PredictionSettings,
    /// Auto-start is paused.
    pub paused: bool,
    pub now: Option<OpenPredictionView>,
    /// The last ten, newest first.
    pub recent: Vec<RecentPredictionView>,
    /// The last prediction problem, e.g. "Another prediction is already running.".
    pub notice: Option<String>,
}
