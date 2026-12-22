//! The Tauri shell: runs `pallago_core::App` and exposes its `Backend` to the Svelte screens as
//! commands, and pushes its `Event`s to the webview on the `pallago` event.
#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use pallago_core::api::{
    Backend, Cover, Event, EventSink, HostRoute, HostView, OptionsLayout, PlayView,
    PlayerFileDraft, RecentRoom, RoomLookup, SessionView, TrackerFilter,
};
use pallago_core::seams::{HelperConfig, Os};
// overlay:
use pallago_core::api::{OverlayView, OverlayWidget};
use pallago_core::seams::OverlayAssets;
// recipes:
use pallago_core::api::{RecipeGame, RecipePlan, RecipeRemoval, RecipeView};
// twitch:
use pallago_core::api::{PredictionSettings, TwitchQuestion, TwitchView};
// flows:
use pallago_core::api::{RunsSort, SavedGame, StartView};
use pallago_core::{App, AppOptions};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

/// The event name the screens subscribe to. Payload: an `api::Event`.
const EVENT: &str = "pallago";
/// Emitted with a `string[]` of patch paths once the screens are listening.
const OPEN_FILES_EVENT: &str = "open-files";

/// Pushes every core event to the webview.
struct WebviewSink(AppHandle);

impl EventSink for WebviewSink {
    fn emit(&self, event: Event) {
        let _ = self.0.emit(EVENT, event);
    }
}

/// Patch files the OS asked us to open, held until the screens say they are listening. Without
/// the queue, a file opened at launch would be emitted before anyone is subscribed and lost.
#[derive(Default)]
struct OpenFiles {
    ready: bool,
    queue: Vec<String>,
}

impl OpenFiles {
    /// Returns the paths to emit now. Empty-handed means the path was queued.
    fn push(&mut self, path: String) -> Option<Vec<String>> {
        if self.ready {
            Some(vec![path])
        } else {
            self.queue.push(path);
            None
        }
    }

    /// The screens are listening: drain the queue and emit directly from now on.
    fn ready(&mut self) -> Vec<String> {
        self.ready = true;
        std::mem::take(&mut self.queue)
    }
}

struct OpenFilesState(Mutex<OpenFiles>);

fn offer_file(handle: &AppHandle, path: String) {
    let state = handle.state::<OpenFilesState>();
    let emit_now = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(path);
    if let Some(paths) = emit_now {
        let _ = handle.emit(OPEN_FILES_EVENT, paths);
    }
}

/// The arguments that name existing files, made absolute against `cwd`. Windows and Linux pass a
/// double-clicked patch as an argument, to this process or to a second one (see `hand_over`).
fn file_args(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<String> {
    args.into_iter()
        .map(|arg| cwd.join(arg))
        .filter(|path| path.is_file())
        .filter_map(|path| path.to_str().map(str::to_owned))
        .collect()
}

/// A second launch on Windows or Linux: the single-instance plugin stops it and passes its
/// arguments here, so the running app opens the files and comes to the front.
#[cfg(any(target_os = "windows", target_os = "linux"))]
fn hand_over(handle: &AppHandle, argv: Vec<String>, cwd: String) {
    for path in file_args(argv.into_iter().skip(1), Path::new(&cwd)) {
        offer_file(handle, path);
    }
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

// ---------- Commands: one per `Backend` method, same name, same arguments ----------

#[tauri::command]
async fn session(app: State<'_, App>) -> Result<SessionView, String> {
    Ok(app.session().await)
}

#[tauri::command]
async fn set_tracker_filter(app: State<'_, App>, filter: TrackerFilter) -> Result<(), String> {
    app.set_tracker_filter(filter).await;
    Ok(())
}

#[tauri::command]
async fn look_up_room(app: State<'_, App>, input: String) -> Result<RoomLookup, String> {
    app.look_up_room(input).await
}

#[tauri::command]
async fn join(
    app: State<'_, App>,
    target: String,
    name: String,
    password: Option<String>,
) -> Result<(), String> {
    app.join(target, name, password).await;
    Ok(())
}

#[tauri::command]
async fn disconnect(app: State<'_, App>) -> Result<(), String> {
    app.disconnect().await;
    Ok(())
}

#[tauri::command]
async fn recent_rooms(app: State<'_, App>) -> Result<Vec<RecentRoom>, String> {
    Ok(app.recent_rooms().await)
}

#[tauri::command]
async fn catalog_games(app: State<'_, App>) -> Result<Vec<String>, String> {
    app.catalog_games().await
}

#[tauri::command]
async fn game_options(app: State<'_, App>, game: String) -> Result<OptionsLayout, String> {
    app.game_options(game).await
}

#[tauri::command]
async fn player_name_problem(app: State<'_, App>, name: String) -> Result<Option<String>, String> {
    Ok(app.player_name_problem(name).await)
}

#[tauri::command]
async fn player_file_draft(
    app: State<'_, App>,
    game: String,
) -> Result<Option<PlayerFileDraft>, String> {
    Ok(app.player_file_draft(game).await)
}

#[tauri::command]
async fn player_file_name(
    app: State<'_, App>,
    game: String,
    name: String,
) -> Result<String, String> {
    Ok(app.player_file_name(game, name).await)
}

#[tauri::command]
async fn player_file_yaml(
    app: State<'_, App>,
    game: String,
    name: String,
    values: Map<String, Value>,
) -> Result<String, String> {
    app.player_file_yaml(game, name, values).await
}

#[tauri::command]
async fn save_player_file(
    app: State<'_, App>,
    game: String,
    name: String,
    values: Map<String, Value>,
    path: String,
) -> Result<(), String> {
    app.save_player_file(game, name, values, path).await
}

#[tauri::command]
async fn host(app: State<'_, App>) -> Result<HostView, String> {
    Ok(app.host().await)
}

#[tauri::command]
async fn host_add(app: State<'_, App>, paths: Vec<String>) -> Result<(), String> {
    app.host_add(paths).await;
    Ok(())
}

#[tauri::command]
async fn host_remove(app: State<'_, App>, id: String) -> Result<(), String> {
    app.host_remove(id).await;
    Ok(())
}

#[tauri::command]
async fn host_create(app: State<'_, App>, route: HostRoute) -> Result<(), String> {
    app.host_create(route).await;
    Ok(())
}

#[tauri::command]
async fn host_stop(app: State<'_, App>) -> Result<(), String> {
    app.host_stop().await;
    Ok(())
}

#[tauri::command]
async fn host_reset(app: State<'_, App>) -> Result<(), String> {
    app.host_reset().await;
    Ok(())
}

#[tauri::command]
async fn is_patch_file(app: State<'_, App>, path: String) -> Result<bool, String> {
    Ok(app.is_patch_file(path).await)
}

#[tauri::command]
async fn play_open(app: State<'_, App>, path: String) -> Result<PlayView, String> {
    app.play_open(path).await
}

#[tauri::command]
async fn play_choose_retroarch(app: State<'_, App>, path: String) -> Result<(), String> {
    app.play_choose_retroarch(path).await;
    Ok(())
}

#[tauri::command]
async fn play_install_core(app: State<'_, App>) -> Result<(), String> {
    app.play_install_core().await
}

#[tauri::command]
async fn play_open_retroarch(app: State<'_, App>) -> Result<(), String> {
    app.play_open_retroarch().await
}

#[tauri::command]
async fn play_refresh(app: State<'_, App>) -> Result<(), String> {
    app.play_refresh().await;
    Ok(())
}

#[tauri::command]
async fn play_choose_rom(app: State<'_, App>, path: String) -> Result<(), String> {
    app.play_choose_rom(path).await;
    Ok(())
}

#[tauri::command]
async fn play_set_room_address(app: State<'_, App>, address: String) -> Result<(), String> {
    app.play_set_room_address(address).await;
    Ok(())
}

#[tauri::command]
async fn play_start(app: State<'_, App>) -> Result<(), String> {
    app.play_start().await;
    Ok(())
}

#[tauri::command]
async fn play_stop(app: State<'_, App>) -> Result<(), String> {
    app.play_stop().await;
    Ok(())
}

// play:
#[tauri::command]
async fn play_set_password(app: State<'_, App>, password: String) -> Result<(), String> {
    app.play_set_password(password).await;
    Ok(())
}

// chat:
#[tauri::command]
async fn say(app: State<'_, App>, text: String) -> Result<(), String> {
    app.say(text).await
}

// library:
#[tauri::command]
async fn library(app: State<'_, App>) -> Result<pallago_core::api::LibraryView, String> {
    Ok(app.library().await)
}

#[tauri::command]
async fn library_add_folder(app: State<'_, App>, path: String) -> Result<(), String> {
    app.library_add_folder(path).await;
    Ok(())
}

#[tauri::command]
async fn library_remove_folder(app: State<'_, App>, path: String) -> Result<(), String> {
    app.library_remove_folder(path).await;
    Ok(())
}

#[tauri::command]
async fn library_rescan(app: State<'_, App>) -> Result<(), String> {
    app.library_rescan().await;
    Ok(())
}

// library-frontend:
#[tauri::command]
async fn library_art(app: State<'_, App>, game: String) -> Result<Option<Cover>, String> {
    Ok(app.library_art(game).await)
}

// community:
use pallago_core::api::{CommunityView, PendingInstall};

#[tauri::command]
async fn community(app: State<'_, App>) -> Result<CommunityView, String> {
    Ok(app.community().await)
}

#[tauri::command]
async fn community_retry(app: State<'_, App>) -> Result<CommunityView, String> {
    Ok(app.community_retry().await)
}

#[tauri::command]
async fn community_inspect_file(
    app: State<'_, App>,
    path: String,
) -> Result<PendingInstall, String> {
    app.community_inspect_file(path).await
}

#[tauri::command]
async fn community_install_file(
    app: State<'_, App>,
    path: String,
    sha256: String,
) -> Result<CommunityView, String> {
    app.community_install_file(path, sha256).await
}

#[tauri::command]
async fn community_install(app: State<'_, App>, id: String) -> Result<CommunityView, String> {
    app.community_install(id).await
}

#[tauri::command]
async fn community_install_changed(
    app: State<'_, App>,
    id: String,
    version: String,
    sha256: String,
) -> Result<CommunityView, String> {
    app.community_install_changed(id, version, sha256).await
}

#[tauri::command]
async fn community_remove(app: State<'_, App>, path: String) -> Result<CommunityView, String> {
    app.community_remove(path).await
}

#[tauri::command]
async fn community_show_after_dark(app: State<'_, App>, on: bool) -> Result<CommunityView, String> {
    Ok(app.community_show_after_dark(on).await)
}

#[tauri::command]
async fn community_show_non_games(app: State<'_, App>, on: bool) -> Result<CommunityView, String> {
    Ok(app.community_show_non_games(on).await)
}

#[tauri::command]
async fn is_world_file(app: State<'_, App>, path: String) -> Result<bool, String> {
    Ok(app.is_world_file(path).await)
}

// overlay:
#[tauri::command]
async fn overlay(app: State<'_, App>) -> Result<OverlayView, String> {
    Ok(app.overlay().await)
}

#[tauri::command]
async fn overlay_set(app: State<'_, App>, on: bool, port: u16) -> Result<OverlayView, String> {
    Ok(app.overlay_set(on, port).await)
}

#[tauri::command]
async fn overlay_set_widget(
    app: State<'_, App>,
    widget: String,
    settings: OverlayWidget,
) -> Result<OverlayView, String> {
    Ok(app.overlay_set_widget(widget, settings).await)
}

#[tauri::command]
async fn overlay_preview(app: State<'_, App>) -> Result<(), String> {
    app.overlay_preview().await
}

#[tauri::command]
async fn overlay_show_recap(app: State<'_, App>, show: bool) -> Result<OverlayView, String> {
    Ok(app.overlay_show_recap(show).await)
}

#[tauri::command]
async fn overlay_reset_session(app: State<'_, App>) -> Result<(), String> {
    app.overlay_reset_session().await;
    Ok(())
}

// recipes:
#[tauri::command]
async fn recipes(app: State<'_, App>) -> Result<Vec<RecipeGame>, String> {
    Ok(app.recipes().await)
}

#[tauri::command]
async fn recipe_open(app: State<'_, App>, id: String) -> Result<RecipeView, String> {
    app.recipe_open(id).await
}

#[tauri::command]
async fn recipe_choose_folder(
    app: State<'_, App>,
    id: String,
    path: String,
) -> Result<RecipeView, String> {
    app.recipe_choose_folder(id, path).await
}

#[tauri::command]
async fn recipe_prepare(app: State<'_, App>, id: String) -> Result<RecipePlan, String> {
    app.recipe_prepare(id).await
}

#[tauri::command]
async fn recipe_install(app: State<'_, App>, id: String) -> Result<RecipeView, String> {
    app.recipe_install(id).await
}

#[tauri::command]
async fn recipe_remove(app: State<'_, App>, id: String) -> Result<RecipeRemoval, String> {
    app.recipe_remove(id).await
}

#[tauri::command]
async fn recipe_play(
    app: State<'_, App>,
    id: String,
    address: String,
    slot: String,
    password: String,
) -> Result<RecipeView, String> {
    app.recipe_play(id, address, slot, password).await
}

#[tauri::command]
async fn recipe_delete_leftovers(app: State<'_, App>, id: String) -> Result<RecipeRemoval, String> {
    app.recipe_delete_leftovers(id).await
}

#[tauri::command]
async fn recipe_keep_leftovers(app: State<'_, App>, id: String) -> Result<RecipeView, String> {
    app.recipe_keep_leftovers(id).await
}

// twitch:
#[tauri::command]
async fn twitch(app: State<'_, App>) -> Result<TwitchView, String> {
    Ok(app.twitch().await)
}

#[tauri::command]
async fn twitch_connect(app: State<'_, App>) -> Result<TwitchView, String> {
    Ok(app.twitch_connect().await)
}

#[tauri::command]
async fn twitch_cancel_connect(app: State<'_, App>) -> Result<TwitchView, String> {
    Ok(app.twitch_cancel_connect().await)
}

#[tauri::command]
async fn twitch_disconnect(app: State<'_, App>) -> Result<TwitchView, String> {
    Ok(app.twitch_disconnect().await)
}

#[tauri::command]
async fn twitch_start(app: State<'_, App>, question: TwitchQuestion) -> Result<TwitchView, String> {
    Ok(app.twitch_start(question).await)
}

#[tauri::command]
async fn twitch_cancel(app: State<'_, App>) -> Result<TwitchView, String> {
    Ok(app.twitch_cancel().await)
}

#[tauri::command]
async fn twitch_set_auto(
    app: State<'_, App>,
    question: TwitchQuestion,
    on: bool,
) -> Result<TwitchView, String> {
    Ok(app.twitch_set_auto(question, on).await)
}

#[tauri::command]
async fn twitch_set_settings(
    app: State<'_, App>,
    settings: PredictionSettings,
) -> Result<TwitchView, String> {
    Ok(app.twitch_set_settings(settings).await)
}

#[tauri::command]
async fn twitch_pause(app: State<'_, App>, paused: bool) -> Result<TwitchView, String> {
    Ok(app.twitch_pause(paused).await)
}

// flows:
#[tauri::command]
async fn games(app: State<'_, App>) -> Result<Vec<SavedGame>, String> {
    Ok(app.games().await)
}

#[tauri::command]
async fn runs_sort(app: State<'_, App>) -> Result<RunsSort, String> {
    Ok(app.runs_sort().await)
}

#[tauri::command]
async fn set_runs_sort(app: State<'_, App>, sort: RunsSort) -> Result<(), String> {
    app.set_runs_sort(sort).await;
    Ok(())
}

#[tauri::command]
async fn game_new(
    app: State<'_, App>,
    game: String,
    recipe: Option<String>,
    name: String,
    values: Map<String, Value>,
    title: Option<String>,
) -> Result<SavedGame, String> {
    app.game_new(game, recipe, name, values, title).await
}

#[tauri::command]
async fn game_start(app: State<'_, App>, id: String) -> Result<(), String> {
    app.game_start(id).await
}

// runfix-flow: the game starts once the start is ready.
#[tauri::command]
async fn game_launch(app: State<'_, App>, id: String) -> Result<(), String> {
    app.game_launch(id).await
}

#[tauri::command]
async fn game_answer(app: State<'_, App>, yes: bool) -> Result<(), String> {
    app.game_answer(yes).await;
    Ok(())
}

#[tauri::command]
async fn game_cancel(app: State<'_, App>) -> Result<(), String> {
    app.game_cancel().await;
    Ok(())
}

#[tauri::command]
async fn game_forget(app: State<'_, App>, id: String) -> Result<(), String> {
    app.game_forget(id).await
}

#[tauri::command]
async fn game_start_view(app: State<'_, App>) -> Result<Option<StartView>, String> {
    Ok(app.game_start_view().await)
}

#[tauri::command]
async fn game_save_settings(app: State<'_, App>, id: String, path: String) -> Result<(), String> {
    app.game_save_settings(id, path).await
}

// invited: "I was invited"'s commands.
#[tauri::command]
async fn invite_look_up(app: State<'_, App>, input: String) -> Result<RoomLookup, String> {
    app.invite_look_up(input).await
}

#[tauri::command]
async fn game_join(
    app: State<'_, App>,
    target: String,
    name: String,
    game: String,
    title: Option<String>,
) -> Result<SavedGame, String> {
    app.game_join(target, name, game, title).await
}

#[tauri::command]
async fn game_join_file(
    app: State<'_, App>,
    path: String,
    title: Option<String>,
) -> Result<SavedGame, String> {
    app.game_join_file(path, title).await
}

#[tauri::command]
async fn game_rename(app: State<'_, App>, id: String, title: String) -> Result<SavedGame, String> {
    app.game_rename(id, title).await
}

#[tauri::command]
async fn game_set_password(
    app: State<'_, App>,
    id: String,
    password: String,
) -> Result<(), String> {
    app.game_set_password(id, password).await
}

#[tauri::command]
async fn game_add_file(app: State<'_, App>, id: String, path: String) -> Result<(), String> {
    app.game_add_file(id, path).await
}

// finished-rom: the two files a website made, checked by the helper.
#[tauri::command]
async fn site_files(
    app: State<'_, App>,
    game: String,
    paths: Vec<String>,
) -> Result<pallago_core::api::SiteFiles, String> {
    app.site_files(game, paths).await
}

// finished-rom: a game made on its website, from the ROM and the settings file it gave back.
#[tauri::command]
async fn game_new_from_site(
    app: State<'_, App>,
    game: String,
    rom: String,
    settings: String,
    friends: bool,
    title: Option<String>,
) -> Result<SavedGame, String> {
    app.game_new_from_site(game, rom, settings, friends, title)
        .await
}

// friends: a game set up here for friends.
#[tauri::command]
async fn friends_new(
    app: State<'_, App>,
    game: String,
    recipe: Option<String>,
    name: String,
    values: Map<String, Value>,
    title: Option<String>,
) -> Result<SavedGame, String> {
    app.friends_new(game, recipe, name, values, title).await
}

#[tauri::command]
async fn friends_add(app: State<'_, App>, id: String, path: String) -> Result<SavedGame, String> {
    app.friends_add(id, path).await
}

#[tauri::command]
async fn friends_remove(
    app: State<'_, App>,
    id: String,
    name: String,
) -> Result<SavedGame, String> {
    app.friends_remove(id, name).await
}

#[tauri::command]
async fn friends_start(app: State<'_, App>, id: String, website: bool) -> Result<(), String> {
    app.friends_start(id, website).await
}

/// flows: issue #34: the save dialog starts in Documents, not in whatever folder was used last.
#[tauri::command]
fn default_save_path(app: AppHandle, name: String) -> String {
    match app.path().document_dir() {
        Ok(dir) => dir.join(&name).to_string_lossy().into_owned(),
        Err(_) => name,
    }
}

/// The overlay pages from the files the app bundles (in dev, Tauri reads `ui/dist` instead, so
/// run `npm run build` there first).
struct BundledPages(AppHandle);

impl OverlayAssets for BundledPages {
    fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
        let asset = self.0.asset_resolver().get(path.to_string())?;
        // Tauri answers a missing file with index.html; that is a missing file here.
        if asset.mime_type.starts_with("text/html") && !path.ends_with(".html") {
            return None;
        }
        Some((asset.bytes, asset.mime_type))
    }
}

/// Called by the screens after they subscribe to `open-files`. Returns what arrived before.
#[tauri::command]
fn open_files_ready(open_files: State<'_, OpenFilesState>) -> Vec<String> {
    open_files
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .ready()
}

// ---------- Startup ----------

/// Everything in the process environment that is valid Unicode, as the helper needs it.
fn inherited_env() -> BTreeMap<String, String> {
    std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// The helper: the one bundled in the app's resources, or in debug builds the one from
/// `mise run setup`. A release build without a bundled helper runs with none.
fn find_helper(
    resource_dir: Option<PathBuf>,
    data_dir: &Path,
    env: &BTreeMap<String, String>,
) -> Option<HelperConfig> {
    let os = Os::current();
    resource_dir
        .and_then(|dir| HelperConfig::bundled(os, &dir, &data_dir.join("Archipelago"), env))
        .or_else(|| {
            if cfg!(debug_assertions) {
                HelperConfig::development(os, &HelperConfig::repo_root(), env)
            } else {
                None
            }
        })
}

fn main() {
    let builder = tauri::Builder::default();
    // Registered first, as the plugin requires, so a second launch exits before doing anything else.
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(hand_over));
    let tauri_app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(OpenFilesState(Mutex::new(OpenFiles::default())))
        .invoke_handler(tauri::generate_handler![
            session,
            set_tracker_filter,
            look_up_room,
            join,
            disconnect,
            recent_rooms,
            catalog_games,
            game_options,
            player_name_problem,
            player_file_draft,
            player_file_name,
            player_file_yaml,
            save_player_file,
            host,
            host_add,
            host_remove,
            host_create,
            host_stop,
            host_reset,
            is_patch_file,
            play_open,
            play_choose_retroarch,
            play_install_core,
            play_open_retroarch,
            play_refresh,
            play_choose_rom,
            play_set_room_address,
            play_start,
            play_stop,
            open_files_ready,
            // play:
            play_set_password,
            // chat:
            say,
            // library:
            library,
            library_add_folder,
            library_remove_folder,
            library_rescan,
            // library-frontend:
            library_art,
            // community:
            community,
            community_retry,
            community_inspect_file,
            community_install_file,
            community_install,
            community_install_changed,
            community_remove,
            community_show_after_dark,
            community_show_non_games,
            is_world_file,
            // overlay:
            overlay,
            overlay_set,
            overlay_set_widget,
            overlay_preview,
            overlay_show_recap,
            overlay_reset_session,
            // recipes:
            recipes,
            recipe_open,
            recipe_choose_folder,
            recipe_prepare,
            recipe_install,
            recipe_remove,
            recipe_play,
            recipe_delete_leftovers,
            recipe_keep_leftovers,
            // twitch:
            twitch,
            twitch_connect,
            twitch_cancel_connect,
            twitch_disconnect,
            twitch_start,
            twitch_cancel,
            twitch_set_auto,
            twitch_set_settings,
            twitch_pause,
            // flows:
            games,
            runs_sort,
            set_runs_sort,
            game_new,
            game_start,
            game_answer,
            game_cancel,
            game_forget,
            game_start_view,
            game_save_settings,
            default_save_path,
            // invited:
            invite_look_up,
            game_join,
            game_join_file,
            game_rename,
            game_set_password,
            game_add_file,
            // finished-rom:
            site_files,
            game_new_from_site,
            // runfix-flow:
            game_launch,
            // friends:
            friends_new,
            friends_add,
            friends_remove,
            friends_start,
        ])
        .setup(|app| {
            let data_dir = pallago_core::platform::default_app_data_dir()
                .ok_or("pallago couldn't find its data folder in your home folder.")?;
            let env = inherited_env();
            let helper = find_helper(app.path().resource_dir().ok(), &data_dir, &env);

            // App::new spawns tasks, so it needs a tokio runtime entered on this thread.
            let runtime = tauri::async_runtime::handle();
            let _guard = runtime.inner().enter();
            let core = App::new(AppOptions {
                data_dir,
                helper,
                sink: std::sync::Arc::new(WebviewSink(app.handle().clone())),
            });
            // overlay: starts the server too, if the streamer left it on.
            let overlay_core = core.clone();
            let pages = std::sync::Arc::new(BundledPages(app.handle().clone()));
            tauri::async_runtime::spawn(async move { overlay_core.start_overlay(pages).await });
            // twitch: loads the login and opens the event stream.
            let twitch_core = core.clone();
            tauri::async_runtime::spawn(async move { twitch_core.start_twitch().await });
            app.manage(core);

            // For evidence screenshots: force light or dark without changing the system setting.
            // Debug builds only, so an inherited variable never changes a shipped app.
            if cfg!(debug_assertions)
                && let Some(window) = app.get_webview_window("main")
            {
                match std::env::var("PALLAGO_APPEARANCE").as_deref() {
                    Ok("light") => window.set_theme(Some(tauri::Theme::Light))?,
                    Ok("dark") => window.set_theme(Some(tauri::Theme::Dark))?,
                    _ => {}
                }
            }

            // Windows and Linux pass a patch's path as a command-line argument.
            let cwd = std::env::current_dir().unwrap_or_default();
            for path in file_args(std::env::args().skip(1), &cwd) {
                offer_file(app.handle(), path);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Pallago");

    tauri_app.run(|handle, event| match event {
        // macOS delivers a double-clicked patch as an Apple event, not as an argument.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            for path in urls.iter().filter_map(|url| url.to_file_path().ok()) {
                if let Some(path) = path.to_str() {
                    offer_file(handle, path.to_owned());
                }
            }
        }
        RunEvent::Exit => {
            // twitch: cancels pallago's open prediction before the app quits.
            tauri::async_runtime::block_on(handle.state::<App>().shutdown_twitch());
            handle.state::<App>().shutdown()
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::{OpenFiles, file_args};
    use std::fs;

    #[test]
    fn paths_queue_until_the_screens_are_ready_then_emit_directly() {
        let mut open = OpenFiles::default();
        assert_eq!(open.push("a.apemerald".into()), None);
        assert_eq!(open.push("b.apemerald".into()), None);
        assert_eq!(open.ready(), vec!["a.apemerald", "b.apemerald"]);
        assert_eq!(
            open.push("c.apemerald".into()),
            Some(vec!["c.apemerald".into()])
        );
        assert!(open.ready().is_empty());
    }

    #[test]
    fn file_args_keeps_existing_files_and_resolves_them_against_cwd() {
        let dir = std::env::temp_dir().join(format!("pallago-file-args-{}", std::process::id()));
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("a.apemerald"), "").unwrap();
        let absolute = dir.join("sub").join("b.apemerald");
        fs::write(&absolute, "").unwrap();
        let args = [
            "a.apemerald".to_owned(),
            absolute.to_str().unwrap().to_owned(),
            "missing.apemerald".to_owned(),
            "sub".to_owned(),
            "--flag".to_owned(),
        ];
        let found = file_args(args, &dir);
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            vec![
                dir.join("a.apemerald").to_str().unwrap().to_owned(),
                absolute.to_str().unwrap().to_owned(),
            ]
        );
    }
}
