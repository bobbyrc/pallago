//! The app: one `App` that implements `api::Backend` for the screens. It owns the services (the
//! session store, availability, client, catalog, hosting and play) and turns every change into an
//! `api::Event` snapshot for the sink. Ported from the actions in the former Swift `JoinView`, `PlayerFileView`,
//! `HostView`, `PlayView` and `PallagoApp`.

use crate::ap_client::{ApClient, WsConnector};
use crate::api::{
    self, Backend, ConnectionStatus, Event, EventSink, GameOptionGroup, HostRoute, HostView,
    OptionsLayout, PlayView, PlayerFileDraft, RecentRoom, RoomLookup, SessionView, TrackerFilter,
};
// rom-onboarding:
use crate::api::RecipeProgress;
use crate::availability::{AvailabilityService, HelperLaunch, REPLY_DEADLINE};
use crate::catalog::{self, Catalog, CatalogError, CatalogRun, GameOptions};
use crate::game_files::{self, MadeFrom};
use crate::helper::Availability;
use crate::host::{HostLaunch, HostService};
use crate::library::{self, LibraryState};
use crate::platform::{self, RetroArchPaths};
use crate::play_checklist::{
    Link, PatchInfo as OpenPatch, PlaySetup, RomCheck, can_play, play_address, play_checklist,
    play_script_error, supported_game,
};
use crate::play_supervisor::{JoinFn, LINK_TIMEOUT, NativeClient, PlayPlan, PlaySupervisor};
use crate::process::ProcessLauncher;
use crate::room_link::{self, JoinTarget, RECENT_LIMIT, fetch_room, parse_join_target};
use crate::seams::{BoxFuture, HelperConfig, Launcher, Notify, Os};
use crate::session::{SessionState, Store, session_view};
// overlay:
use crate::api::{OverlayView, OverlayWidget};
use crate::overlay::{self, FeedEvent};
use crate::overlay_server::{DEFAULT_PORT, OverlayServer, SnapshotFrame, WIDGETS};
use crate::seams::OverlayAssets;
use crate::settings::{self, Settings};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use uuid::Uuid;

const NO_HELPER_PATCH: &str = "pallago's helper isn't installed, so it can't read patch files.";
const GENERIC_PLAY_ERROR: &str = "Something went wrong inside pallago.";
const LOOK_UP_PROBLEM: &str = "That doesn't look like a room link. It should look like https://archipelago.gg/room/… or archipelago.gg:38281.";
const JOIN_REPLACED: &str = "The tracker joined another game instead. Try again.";
const ROOM_SILENT: &str =
    "The room didn't answer. Check the address with your host, then try again.";
const JOIN_POLL: Duration = Duration::from_millis(100);

/// Where the app keeps its files and who hears about changes.
pub struct AppOptions {
    /// Pallago's per-user data folder (platform::app_data_dir / default_app_data_dir). Created if missing.
    pub data_dir: PathBuf,
    /// availability_helper.py with its Python (HelperConfig::bundled or ::development); None when not installed.
    /// catalog.py, host.py, play.py and the bridge are found beside it with `running`.
    pub helper: Option<HelperConfig>,
    pub sink: Arc<dyn EventSink>,
}

/// pc-installed: reads which PC games Steam installed, by Archipelago's name: their folders.
pub type SteamScan = Arc<dyn Fn() -> std::collections::BTreeMap<String, String> + Send + Sync>;

/// Everything the app reaches outside itself. `Deps::real()` is the shipping set; tests fake each.
pub struct Deps {
    pub os: Os,
    pub connector: Arc<dyn crate::seams::Connector>,
    pub fetch: Arc<dyn crate::seams::Fetch>,
    pub launcher: Arc<dyn Launcher>,
    /// None: catalog.py beside `helper`, via catalog::live_runner.
    pub catalog_run: Option<CatalogRun>,
    pub retroarch: RetroArchPaths,
    pub quit_retroarch: crate::play_supervisor::QuitRetroArch,
    pub reply_deadline: Duration,
    pub host_start_deadline: Duration,
    pub link_timeout: Duration,
    pub join_timeout: Duration,
    // library-frontend:
    /// Downloads box art; the real one follows no redirects off GitHub's hosts and stops at MAX_ART.
    pub art_fetch: Arc<dyn crate::seams::Fetch>,
    // community:
    /// Fetches the community list and downloads worlds; the real one allows GitHub's hosts only.
    pub community_fetch: Arc<dyn crate::seams::Fetch>,
    // recipes:
    /// Downloads recipe files; the real one allows GitHub's hosts only.
    pub recipe_fetch: Arc<dyn crate::seams::Fetch>,
    /// Runs a recipe's programs, such as a mod loader's installer.
    pub recipe_runner: Arc<dyn crate::recipe_setup::Runner>,
    /// Starts a PC game.
    pub recipe_spawn: crate::recipe_setup::Spawn,
    /// The recipes' texts.
    pub recipes: Vec<String>,
    // rom-onboarding:
    /// The RetroArch a player without one gets; None where there is no official build.
    pub retroarch_build: Option<crate::retroarch_install::RetroArchBuild>,
    // snes-sni: the SNI an SNES game needs; None where there is no official build.
    pub sni_build: Option<crate::sni::SniBuild>,
    // twitch:
    /// Twitch's HTTP (the login and Helix); the real one reaches Twitch only.
    pub twitch_http: Arc<dyn crate::seams::Http>,
    /// Keeps the Twitch login in the OS keychain.
    pub keychain: Arc<dyn crate::seams::Keychain>,
    /// Opens the EventSub socket.
    pub twitch_connector: Arc<dyn crate::seams::Connector>,
    /// Empty: this build is not set up for Twitch.
    pub twitch_client_id: String,
    pub eventsub_url: String,
    // pc-installed:
    /// None: read Steam's records under `retroarch`'s home folder, for its OS.
    pub steam_scan: Option<SteamScan>,
}

impl Deps {
    pub fn real() -> Deps {
        Deps {
            os: Os::current(),
            connector: Arc::new(WsConnector),
            fetch: Arc::new(room_link::HttpFetch::new()),
            launcher: Arc::new(ProcessLauncher),
            catalog_run: None,
            retroarch: RetroArchPaths::system(),
            quit_retroarch: Arc::new(platform::quit_retroarch),
            reply_deadline: REPLY_DEADLINE,
            host_start_deadline: Duration::from_secs(120),
            link_timeout: LINK_TIMEOUT,
            join_timeout: Duration::from_secs(30),
            // library-frontend:
            art_fetch: Arc::new(crate::community::CommunityFetch::with_limit(
                crate::library_art::MAX_ART as u64,
            )),
            community_fetch: Arc::new(crate::community::CommunityFetch::new()),
            recipe_fetch: Arc::new(crate::community::CommunityFetch::with_limit(
                crate::recipe::MAX_RECIPE_DOWNLOAD,
            )),
            recipe_runner: Arc::new(crate::recipe_setup::ProcessRunner),
            recipe_spawn: crate::recipe_setup::spawn_game(),
            recipes: crate::recipe::BUNDLED
                .iter()
                .map(|t| t.to_string())
                .collect(),
            // rom-onboarding:
            retroarch_build: crate::retroarch_install::pinned(Os::current()),
            // snes-sni:
            sni_build: crate::sni::pinned(Os::current()),
            // twitch:
            twitch_http: Arc::new(crate::twitch_net::ReqwestHttp::new()),
            keychain: Arc::new(crate::twitch_net::OsKeychain),
            twitch_connector: Arc::new(WsConnector),
            twitch_client_id: crate::twitch_auth::client_id(),
            eventsub_url: crate::eventsub::EVENTSUB_URL.to_string(),
            steam_scan: None,
        }
    }
}

/// The patch file the player has open on the Play screen.
struct PlayOpen {
    path: PathBuf,
    info: OpenPatch,
    setup: PlaySetup,
    // rom-onboarding:
    /// The ROM is already patched into the output, so a start needn't patch it again.
    patched: bool,
}

struct Inner {
    os: Os,
    data_dir: PathBuf,
    settings_path: PathBuf,
    helper: Option<HelperConfig>,
    sink: Arc<dyn EventSink>,
    fetch: Arc<dyn crate::seams::Fetch>,
    retroarch: RetroArchPaths,
    // rom-onboarding:
    retroarch_build: Option<crate::retroarch_install::RetroArchBuild>,
    // rom-onboarding: one RetroArch install at a time; a cancelled one keeps running.
    retroarch_install: tokio::sync::Mutex<()>,
    // snes-sni: SNI's build, and one SNI install at a time.
    sni_build: Option<crate::sni::SniBuild>,
    sni_install: tokio::sync::Mutex<()>,
    join_timeout: Duration,
    store: Store,
    settings: Mutex<Settings>,
    /// None until the player picks a filter.
    filter: Mutex<Option<TrackerFilter>>,
    /// The room and name of the join that has not reached Connected yet.
    pending: Mutex<Option<(String, String)>>,
    /// Bumped by every join and disconnect, so a join still resolving its link can tell it was cancelled.
    join_generation: AtomicU64,
    /// Option groups already fetched, per game, for saving a player file.
    options: Mutex<HashMap<String, Vec<GameOptionGroup>>>,
    open_patch: Mutex<Option<PlayOpen>>,
    catalog: Option<Catalog>,
    client: Arc<ApClient>,
    host: Arc<HostService>,
    supervisor: Arc<PlaySupervisor>,
    // library:
    library_run: Option<CatalogRun>,
    library: Mutex<LibraryState>,
    // pc-installed: the PC games found in Steam, from the last Library scan.
    steam: Mutex<std::collections::BTreeMap<String, String>>,
    steam_scan: SteamScan,
    // library-frontend:
    /// Caps the cover downloads running at once.
    art_slots: tokio::sync::Semaphore,
    covers: crate::library_art::Covers,
    art_fetch: Arc<dyn crate::seams::Fetch>,
    // community:
    community_fetch: Arc<dyn crate::seams::Fetch>,
    /// The bundled Archipelago's version; None without the helper.
    ap_version: Option<String>,
    /// Where Archipelago loads `.apworld` files from; None without the helper.
    worlds_dir: Option<PathBuf>,
    community: Mutex<CommunityState>,
    // overlay:
    overlay: Mutex<OverlayRuntime>,
    /// One on, off or port change at a time, so the server always ends up matching the settings.
    overlay_switching: tokio::sync::Mutex<()>,
    // recipes:
    recipe_fetch: Arc<dyn crate::seams::Fetch>,
    recipe_runner: Arc<dyn crate::recipe_setup::Runner>,
    recipe_spawn: crate::recipe_setup::Spawn,
    recipe_texts: Vec<String>,
    recipes: Mutex<recipes::RecipesState>,
    // twitch:
    twitch: crate::twitch::TwitchService,
    // flows:
    flows: Mutex<flows::FlowState>,
}

/// The app as the screens see it. Cheap to clone: every clone shares the same state.
#[derive(Clone)]
pub struct App {
    inner: Arc<Inner>,
}

impl App {
    /// Must be called inside a tokio runtime.
    pub fn new(options: AppOptions) -> App {
        App::with_deps(options, Deps::real())
    }

    pub fn with_deps(options: AppOptions, deps: Deps) -> App {
        let AppOptions {
            data_dir,
            helper,
            sink,
        } = options;
        let _ = fs::create_dir_all(&data_dir);
        let settings_path = data_dir.join("settings.json");
        let mut loaded = settings::load(&settings_path);
        if loaded.client_uuid.is_none() {
            loaded.client_uuid = Some(Uuid::new_v4().to_string());
            let _ = loaded.save(&settings_path);
        }
        let client_uuid = loaded.client_uuid.clone().unwrap_or_default();

        let catalog = helper.as_ref().and_then(|h| {
            let run = match deps.catalog_run.clone() {
                Some(run) => run,
                None if script_exists(h, "catalog.py") => {
                    catalog::live_runner(h.running("catalog.py"))
                }
                None => return None,
            };
            Some(Catalog::new(run))
        });

        // library: catalog.py roms, cached beside the game list.
        let library_run = helper
            .as_ref()
            .and_then(|h| match deps.catalog_run.clone() {
                Some(run) => Some(run),
                None if script_exists(h, "catalog.py") => {
                    Some(catalog::live_runner(h.running("catalog.py")))
                }
                None => None,
            });
        // community:
        let ap_version = helper.as_ref().and_then(catalog::archipelago_version);
        let worlds_dir = helper.as_ref().and_then(crate::community::worlds_dir);
        let disabled_dir = data_dir.join(DISABLED_WORLDS);
        let set_aside = {
            let (worlds, disabled) = (worlds_dir.clone(), disabled_dir.clone());
            move || {
                if let Some(worlds) = &worlds {
                    crate::community::set_aside_broken(worlds, &disabled);
                }
            }
        };
        set_aside();

        let Deps {
            os,
            connector,
            fetch,
            launcher,
            // rom-onboarding:
            mut retroarch,
            quit_retroarch,
            reply_deadline,
            host_start_deadline,
            link_timeout,
            join_timeout,
            art_fetch,
            community_fetch,
            recipe_fetch,
            recipe_runner,
            recipe_spawn,
            recipes,
            // twitch:
            twitch_http,
            keychain,
            twitch_connector,
            twitch_client_id,
            eventsub_url,
            // rom-onboarding:
            retroarch_build,
            // snes-sni:
            sni_build,
            steam_scan,
            ..
        } = deps;
        let steam_scan = steam_scan.unwrap_or_else(|| {
            let (os, home, env) = (retroarch.os, retroarch.home.clone(), retroarch.env.clone());
            Arc::new(move || {
                let apps = crate::recipe::steam_apps(os, &home, &env);
                crate::recipe::installed_in_steam(&crate::recipe::steam_games(), &apps)
            })
        });
        // rom-onboarding: pallago's own RetroArch lives under the data folder unless Deps set one.
        retroarch
            .own_dir
            .get_or_insert_with(|| data_dir.join("retroarch"));

        let availability_helper = helper.clone();
        let availability_launcher = launcher.clone();
        let availability_dir = data_dir.clone();
        let availability_set_aside = set_aside.clone();
        let availability_launch: HelperLaunch = Arc::new(move || {
            let Some(config) = availability_helper.as_ref() else {
                return Ok(None);
            };
            availability_set_aside();
            fs::create_dir_all(availability_dir.join("Archipelago"))?;
            availability_launcher.launch(config).map(Some)
        });

        let host_helper = helper.clone();
        let host_launcher = launcher.clone();
        let host_launch: HostLaunch = Arc::new(move |arguments: Vec<String>| {
            let Some(helper) = host_helper.as_ref().filter(|h| script_exists(h, "host.py")) else {
                return Ok(None);
            };
            set_aside();
            let mut config = helper.running("host.py");
            config.arguments.extend(arguments);
            host_launcher.launch(&config).map(Some)
        });

        let covers = crate::library_art::Covers::load(&data_dir);
        let workspace = data_dir.join("Hosted");
        // twitch:
        let twitch_saved = loaded.twitch.clone();

        let inner = Arc::new_cyclic(|weak: &Weak<Inner>| {
            let session_notify = notify_into(weak, Inner::on_session_changed);
            let host_notify = notify_into(weak, Inner::emit_host);
            let play_notify = notify_into(weak, Inner::emit_play);
            let store: Store = Arc::new(Mutex::new(SessionState::default()));
            let availability = AvailabilityService::new(
                store.clone(),
                session_notify.clone(),
                availability_launch,
                reply_deadline,
            );
            let client = ApClient::new(
                store.clone(),
                session_notify,
                connector,
                Some(availability),
                client_uuid,
            );
            let host =
                HostService::new(host_launch, workspace, host_start_deadline, os, host_notify);
            let supervisor =
                PlaySupervisor::new(launcher.clone(), link_timeout, quit_retroarch, play_notify);
            // twitch: saves go into the settings file, which the app owns.
            let twitch_save: crate::twitch::SaveFn = {
                let weak = weak.clone();
                Arc::new(move |saved: crate::twitch::TwitchSaved| {
                    if let Some(inner) = weak.upgrade() {
                        inner.update_settings(|settings| settings.twitch = saved);
                    }
                })
            };
            let twitch = crate::twitch::TwitchService::new(
                crate::twitch::TwitchDeps {
                    http: twitch_http,
                    keychain,
                    connector: twitch_connector,
                    client_id: twitch_client_id,
                    eventsub_url,
                },
                twitch_saved,
                twitch_save,
                notify_into(weak, Inner::emit_twitch),
            );
            Inner {
                os,
                data_dir,
                settings_path,
                helper,
                sink,
                fetch,
                retroarch,
                // rom-onboarding:
                retroarch_build,
                retroarch_install: Default::default(),
                // snes-sni:
                sni_build,
                sni_install: Default::default(),
                join_timeout,
                store,
                settings: Mutex::new(loaded),
                filter: Mutex::new(None),
                pending: Mutex::new(None),
                join_generation: AtomicU64::new(0),
                options: Mutex::new(HashMap::new()),
                open_patch: Mutex::new(None),
                catalog,
                client,
                host,
                supervisor,
                library_run,
                library: Mutex::new(LibraryState::default()),
                steam: Mutex::default(),
                steam_scan,
                // library-frontend:
                art_slots: tokio::sync::Semaphore::new(4),
                covers,
                art_fetch,
                community_fetch,
                ap_version,
                worlds_dir,
                community: Mutex::new(CommunityState::default()),
                overlay: Mutex::new(OverlayRuntime::default()),
                overlay_switching: tokio::sync::Mutex::new(()),
                recipe_fetch,
                recipe_runner,
                recipe_spawn,
                recipe_texts: recipes,
                recipes: Mutex::new(recipes::RecipesState::default()),
                // twitch:
                twitch,
                // flows:
                flows: Mutex::new(flows::FlowState::default()),
            }
        });
        App { inner }
    }

    /// Stops the session, the hosted game and any game being played: call on quit.
    pub fn shutdown(&self) {
        self.inner.client.disconnect();
        self.inner.host.stop();
        self.inner.supervisor.stop();
        // overlay:
        if let Some(server) = lock(&self.inner.overlay).server.take() {
            server.stop();
        }
    }

    // overlay:
    /// Gives the overlay its page files, and starts its server if the streamer left it on. Call
    /// once the window shell can resolve the bundled files.
    pub async fn start_overlay(&self, assets: Arc<dyn OverlayAssets>) {
        lock(&self.inner.overlay).assets = Some(assets);
        if self.inner.overlay_choice().0 {
            overlay_switch(&self.inner).await;
        }
    }

    // twitch:
    /// Loads the Twitch login and opens its event stream. Call once at start.
    pub async fn start_twitch(&self) {
        self.inner.twitch.start().await;
    }

    /// On quit: cancels pallago's open prediction at Twitch, then stops its tasks.
    pub async fn shutdown_twitch(&self) {
        self.inner.twitch.shutdown().await;
    }
}

/// A service's notify closure: holds the app weakly, so a service never keeps it alive.
fn notify_into(weak: &Weak<Inner>, f: fn(&Inner)) -> Notify {
    let weak = weak.clone();
    Arc::new(move || {
        if let Some(inner) = weak.upgrade() {
            f(&inner);
        }
    })
}

fn script_exists(helper: &HelperConfig, script: &str) -> bool {
    helper
        .running(script)
        .arguments
        .first()
        .is_some_and(|path| Path::new(path).exists())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The key a remembered ROM is saved under: the base checksum, else the game.
fn rom_key(info: &OpenPatch) -> String {
    let base = if info.base_checksum.is_empty() {
        &info.game
    } else {
        &info.base_checksum
    };
    format!("rom.{base}")
}

// finished-rom: a finished game's checked ROM is remembered under its patch's path.
fn finished_key(patch: &Path) -> String {
    format!("finished.{}", patch.to_string_lossy())
}

/// The key a checked ROM is remembered under: a finished game's own, else `rom_key`.
fn rom_memory_key(patch: &Path, info: &OpenPatch) -> String {
    if game_files::site_step(&info.game).is_some() {
        finished_key(patch)
    } else {
        rom_key(info)
    }
}

// flows: already in this room as this player (connected or reconnecting), so joining again would only reconnect.
pub(super) fn in_room_as(store: &Store, address: &str, name: &str) -> bool {
    let state = lock(store);
    matches!(
        state.status,
        ConnectionStatus::Connected | ConnectionStatus::Reconnecting
    ) && state.room == address.trim()
        && state.slot_name == name.trim()
}

impl Inner {
    // ---------- Notifications: each builds a fresh snapshot, never while a lock is held ----------

    fn on_session_changed(&self) {
        self.save_pending_room();
        // flows: before the snapshot, so the screens that re-read the saved games see the goal saved.
        self.flows_session_changed();
        self.emit_session();
        // overlay:
        self.overlay_tick();
        // polish: moments go after the snapshot, so the screens already show the item or the goal.
        let moments = std::mem::take(&mut lock(&self.store).moments);
        for moment in moments {
            self.sink.emit(Event::Moment(moment));
        }
        // twitch:
        self.twitch_room();
    }

    /// Remembers the room once the first join of it reaches Connected.
    fn save_pending_room(&self) {
        let (game, refused) = {
            let state = lock(&self.store);
            let refused = matches!(state.status, ConnectionStatus::Refused { .. });
            let game =
                matches!(state.status, ConnectionStatus::Connected).then(|| state.game.clone());
            (game, refused)
        };
        // A refused join is never remembered, and must not be saved by a later connect.
        if refused {
            *lock(&self.pending) = None;
            return;
        }
        let Some(game) = game else { return };
        let Some((target, name)) = lock(&self.pending).take() else {
            return;
        };
        self.update_settings(|settings| {
            settings.recent_rooms = room_link::remember(
                RecentRoom { target, name, game },
                &settings.recent_rooms,
                RECENT_LIMIT,
            );
        });
    }

    fn emit_session(&self) {
        let filter = self.effective_filter();
        let view = session_view(&lock(&self.store), filter);
        self.sink.emit(Event::Session(view));
    }

    fn emit_host(&self) {
        self.sink.emit(Event::Host(self.host.view()));
    }

    fn emit_play(&self) {
        if let Some(view) = self.play_view() {
            self.sink.emit(Event::Play(view));
        }
    }

    /// The filter the screens show: the player's pick, else Available once the helper is ready.
    fn effective_filter(&self) -> TrackerFilter {
        let chosen = *lock(&self.filter);
        if let Some(filter) = chosen {
            return filter;
        }
        let ready = matches!(lock(&self.store).availability, Availability::Ready(_));
        if ready {
            TrackerFilter::Available
        } else {
            TrackerFilter::Left
        }
    }

    fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = lock(&self.settings);
        change(&mut settings);
        // A failed save only costs the next launch its memory; there is no screen to tell yet.
        let _ = settings.save(&self.settings_path);
    }

    // ---------- Join ----------

    fn refuse(&self, room: &str, message: String) {
        self.client.disconnect();
        {
            let mut state = lock(&self.store);
            *state = SessionState::default();
            state.room = room.trim().to_string();
            state.status = ConnectionStatus::Refused { message };
        }
        self.emit_session();
    }

    /// Resolves the target, then connects. Runs until the session ends.
    async fn join(&self, target: String, name: String, password: Option<String>, mine: u64) {
        let name = name.trim().to_string();
        let resolved = match parse_join_target(&target) {
            Some(JoinTarget::Link(link)) => match fetch_room(&link, &*self.fetch).await {
                Ok((address, _players)) => Ok((address, link.canonical())),
                Err(error) => Err(error.message().to_string()),
            },
            Some(JoinTarget::Address(address)) => {
                let address = address.trim().to_string();
                Ok((address.clone(), address))
            }
            None => Err(LOOK_UP_PROBLEM.to_string()),
        };
        // Disconnect or a newer join ran while the link resolved: this join is over.
        if self.join_generation.load(SeqCst) != mine {
            return;
        }
        match resolved {
            Ok((address, room)) => self.join_resolved(address, room, name, password).await,
            Err(message) => self.refuse(&target, message),
        }
    }

    /// Connects to `address`; `room` (its link, if it has one) is what Recent rooms remembers.
    async fn join_resolved(
        &self,
        address: String,
        room: String,
        name: String,
        password: Option<String>,
    ) {
        *lock(&self.pending) = Some((room, name.clone()));
        let password = password.filter(|p| !p.is_empty());
        // recipes:
        self.remember_join_password(password.clone());
        self.client
            .connect(&address, &name, password.as_deref())
            .await;
    }

    async fn look_up_room(&self, input: String) -> Result<RoomLookup, String> {
        match parse_join_target(&input) {
            None => Err(LOOK_UP_PROBLEM.to_string()),
            Some(JoinTarget::Address(address)) => Ok(RoomLookup {
                target: input.trim().to_string(),
                address,
                players: None,
            }),
            Some(JoinTarget::Link(link)) => match fetch_room(&link, &*self.fetch).await {
                Ok((address, players)) => Ok(RoomLookup {
                    target: link.canonical(),
                    address,
                    players: Some(players),
                }),
                Err(error) => Err(error.message().to_string()),
            },
        }
    }

    // ---------- Player file ----------

    fn catalog(&self) -> Result<&Catalog, String> {
        self.catalog
            .as_ref()
            .ok_or_else(|| CatalogError::MissingHelper.message())
    }

    /// Asks catalog.py for a game's options and keeps the groups for saving.
    async fn fetch_options(&self, game: &str) -> Result<GameOptions, String> {
        let reply = self
            .catalog()?
            .options(game)
            .await
            .map_err(|e| e.message())?;
        lock(&self.options).insert(game.to_string(), reply.groups.clone());
        Ok(reply)
    }

    async fn option_groups(&self, game: &str) -> Result<Vec<GameOptionGroup>, String> {
        let cached = lock(&self.options).get(game).cloned();
        match cached {
            Some(groups) => Ok(groups),
            None => Ok(self.fetch_options(game).await?.groups),
        }
    }

    async fn game_options(&self, game: String) -> Result<OptionsLayout, String> {
        let reply = self.fetch_options(&game).await?;
        let (common, more) = catalog::split_options(&reply.groups);
        Ok(OptionsLayout {
            game: reply.game,
            common,
            more,
        })
    }

    /// The YAML for these values, and the changes it records. Writes nothing.
    async fn render_player_file(
        &self,
        game: &str,
        name: &str,
        values: &Map<String, Value>,
    ) -> Result<(String, Map<String, Value>), String> {
        let catalog = self.catalog()?;
        let groups = self.option_groups(game).await?;
        let changes = catalog::changed_options(values, &groups);
        let yaml = catalog
            .player_file(game, name, &changes)
            .await
            .map_err(|e| e.message())?;
        Ok((yaml, changes))
    }

    async fn save_player_file(
        &self,
        game: String,
        name: String,
        values: Map<String, Value>,
        path: String,
    ) -> Result<(), String> {
        let (yaml, changes) = self.render_player_file(&game, &name, &values).await?;
        fs::write(&path, yaml).map_err(|error| format!("Couldn't save the file: {error}"))?;
        let draft = PlayerFileDraft {
            name,
            changes,
            saved_to: Some(path),
        };
        self.update_settings(|settings| {
            settings.player_files.insert(game, draft);
        });
        Ok(())
    }

    // ---------- Host ----------

    fn host_create(self: &Arc<Self>, route: HostRoute) {
        let inner = self.clone();
        // snes-sni: worlds that read their base ROM while generating get the one pallago found.
        let roms = self.found_roms();
        tokio::spawn(async move { inner.host.create(route, &roms).await });
    }

    // ---------- Play ----------

    fn play_view(&self) -> Option<PlayView> {
        let (path, info, setup) = {
            let open = lock(&self.open_patch);
            let open = open.as_ref()?;
            (open.path.clone(), open.info.clone(), open.setup.clone())
        };
        let checklist = play_checklist(&info, &setup, self.os);
        let can = can_play(&checklist);
        // finished-rom:
        let site = game_files::site_step(&info.game);
        Some(PlayView {
            patch: api::PatchInfo {
                path: path.to_string_lossy().into_owned(),
                game: info.game,
                player_name: info.player_name,
                server: info.server,
            },
            checklist,
            can_play: can,
            steps: self.supervisor.step_views(),
            running: self.supervisor.is_running(),
            retroarch_closed: self.supervisor.retroarch_closed(),
            site,
        })
    }

    /// Changes the open patch's setup, then tells the screens.
    fn edit_play(&self, change: impl FnOnce(&mut PlayOpen)) {
        {
            let mut open = lock(&self.open_patch);
            if let Some(open) = open.as_mut() {
                change(open);
            }
        }
        self.emit_play();
    }

    /// Finds RetroArch and its core again, from the chosen install and the disk.
    fn refresh_setup(&self) {
        let game = lock(&self.open_patch)
            .as_ref()
            .map(|open| open.info.game.clone());
        let chosen = lock(&self.settings).retroarch_path.clone();
        let retroarch = self.retroarch.retroarch(chosen.as_deref().map(Path::new));
        let core = game
            .and_then(|game| supported_game(&game, self.os))
            .and_then(|game| self.retroarch.core(&game, retroarch.as_deref()));
        self.edit_play(|open| {
            open.setup.retroarch = retroarch;
            open.setup.core = core;
        });
    }

    async fn play_open(&self, path: String) -> Result<PlayView, String> {
        let Some(helper) = self.helper.as_ref() else {
            return Err(NO_HELPER_PATCH.to_string());
        };
        let mut config = helper.running("play.py");
        config.arguments.extend(["info".to_string(), path.clone()]);
        let lines = self.supervisor.run_script(config).await;
        let info = lines
            .last()
            .and_then(|line| serde_json::from_str::<OpenPatch>(line).ok());
        let Some(info) = info else {
            return Err(play_script_error(&lines).unwrap_or_else(|| GENERIC_PLAY_ERROR.to_string()));
        };
        // rom-onboarding: the Library remembers a found ROM under each base MD5 the patch accepts.
        let remembered = {
            let settings = lock(&self.settings);
            match game_files::site_step(&info.game) {
                // finished-rom: a settings game's file is the ROM itself, which is checked as it is.
                Some(site) if site.made_from == MadeFrom::Settings => Some(path.clone()),
                Some(_) => settings.roms.get(&finished_key(Path::new(&path))).cloned(),
                None => info
                    .base_checksums
                    .iter()
                    .find_map(|md5| settings.roms.get(&format!("rom.{md5}")))
                    .or_else(|| settings.roms.get(&rom_key(&info)))
                    .cloned(),
            }
        };
        // library: the Library's Play button reopens the last patch per game.
        self.update_settings(|settings| {
            settings
                .recent_patches
                .insert(info.game.clone(), path.clone());
        });
        let path = PathBuf::from(&path);
        {
            let mut open_patch = lock(&self.open_patch);
            // Reopening the same file (after RetroArch closed) keeps what the player typed.
            let (setup, patched) = open_patch
                .take()
                .filter(|open| open.path == path)
                .map(|open| (open.setup, open.patched))
                .unwrap_or_default();
            // rom-onboarding: a different patch has no patched ROM yet.
            *open_patch = Some(PlayOpen {
                path,
                info,
                setup,
                patched,
            });
        }
        self.refresh_setup();
        if let Some(rom) = remembered.filter(|rom| Path::new(rom).exists()) {
            self.check_rom(PathBuf::from(rom)).await;
        }
        self.play_view()
            .ok_or_else(|| GENERIC_PLAY_ERROR.to_string())
    }

    async fn play_choose_retroarch(&self, path: String) {
        self.update_settings(|settings| settings.retroarch_path = Some(path));
        self.refresh_setup();
    }

    async fn play_install_core(&self) -> Result<(), String> {
        let (game, retroarch) = {
            let open = lock(&self.open_patch);
            let Some(open) = open.as_ref() else {
                return Ok(());
            };
            (
                supported_game(&open.info.game, self.os),
                open.setup.retroarch.clone(),
            )
        };
        let Some(game) = game else { return Ok(()) };
        let url = platform::core_download_url(self.os, &game.core_file);
        let installed = match self.retroarch.cores_dir(retroarch.as_deref()) {
            Some(cores) => {
                let mut result =
                    platform::install_core(&*self.fetch, &url, &cores, &game.core_file)
                        .await
                        .map(|_| ());
                // Builds that ship their own core info have no folder for Pallago's copy.
                if let (Ok(()), Some(info)) =
                    (&result, self.retroarch.info_dir(retroarch.as_deref()))
                {
                    result = platform::install_core_info(&*self.fetch, &info, &game.core_file)
                        .await
                        .map(|_| ());
                }
                match result {
                    Ok(()) => true,
                    Err(reason) => {
                        eprintln!("pallago: couldn't install the core: {reason}");
                        false
                    }
                }
            }
            None => {
                eprintln!("pallago: couldn't install the core: no RetroArch folder");
                false
            }
        };
        self.refresh_setup();
        if installed {
            Ok(())
        } else {
            Err(format!(
                "Couldn't install it automatically. Open RetroArch, choose Load Core, then Download a Core, and pick “{}”.",
                game.downloader
            ))
        }
    }

    /// Opens the RetroArch the checklist found, without a game, and reaps it when it quits.
    fn open_retroarch(&self) -> Result<(), String> {
        let retroarch = lock(&self.open_patch)
            .as_ref()
            .and_then(|open| open.setup.retroarch.clone());
        let Some(retroarch) = retroarch else {
            return Err("pallago can't find RetroArch.".into());
        };
        // rom-onboarding: pallago's own RetroArch opens with the config pallago writes for it.
        let mut config = None;
        if self.retroarch.is_own(&retroarch)
            && let Some(own_dir) = self.retroarch.own_dir.as_deref()
            && let Some(own_config) = self.retroarch.own_config()
        {
            if let Err(e) = crate::retroarch_install::write_config(self.os, own_dir, &own_config) {
                eprintln!("pallago: couldn't write RetroArch's config: {e}");
            }
            config = Some(own_config);
        }
        let (program, args) =
            platform::open_retroarch_command(self.os, &retroarch, config.as_deref());
        let mut child = std::process::Command::new(program)
            .args(args)
            .spawn()
            .map_err(|_| "Couldn't open RetroArch.".to_string())?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    /// Checks a ROM against the open patch, and remembers it when it is the right one.
    async fn check_rom(&self, rom: PathBuf) {
        let Some(helper) = self.helper.as_ref() else {
            return;
        };
        let (patch, key) = {
            let open = lock(&self.open_patch);
            let Some(open) = open.as_ref() else { return };
            (open.path.clone(), rom_memory_key(&open.path, &open.info))
        };
        self.edit_play(|open| open.setup.rom = RomCheck::Checking);
        let mut config = helper.running("play.py");
        config.arguments.extend([
            "rom".to_string(),
            patch.to_string_lossy().into_owned(),
            rom.to_string_lossy().into_owned(),
        ]);
        let lines = self.supervisor.run_script(config).await;
        let error = play_script_error(&lines);
        let remembered = rom.to_string_lossy().into_owned();
        let result = error
            .clone()
            .map_or_else(|| RomCheck::Ok(rom), RomCheck::Wrong);
        // The player may have opened another patch while play.py ran: that one gets no result.
        // rom-onboarding: a ROM check result (new ROM) means the output must be patched again.
        if !self.edit_open_patch(&patch, |open| {
            open.setup.rom = result;
            open.patched = false;
        }) {
            return;
        }
        if error.is_none() {
            self.update_settings(|settings| {
                settings.roms.insert(key, remembered);
            });
        }
    }

    /// Like `edit_play`, but only when the open patch is still `patch`; false when it is not.
    /// The check and the edit happen under one lock, so a swap cannot land between them.
    fn edit_open_patch(&self, patch: &Path, change: impl FnOnce(&mut PlayOpen)) -> bool {
        let edited = {
            let mut open = lock(&self.open_patch);
            match open.as_mut().filter(|open| open.path == patch) {
                Some(open) => {
                    change(open);
                    true
                }
                None => false,
            }
        };
        if edited {
            self.emit_play();
        }
        edited
    }

    async fn play_choose_rom(&self, path: String) {
        self.check_rom(PathBuf::from(path)).await;
    }

    // rom-onboarding:
    /// Where the open patch's patched ROM goes: `Games/<patch name>` in the data folder.
    fn play_output(&self, open: &PlayOpen) -> PathBuf {
        // finished-rom: the website made the ROM, so the game runs the checked file itself.
        if game_files::site_step(&open.info.game).is_some()
            && let RomCheck::Ok(rom) = &open.setup.rom
        {
            return rom.clone();
        }
        let stem = open
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.data_dir
            .join("Games")
            .join(format!("{stem}{}", open.info.result_file_ending))
    }

    // rom-onboarding:
    /// The open patch's checklist answers, so a start can see what it still needs.
    fn play_setup(&self) -> Option<PlaySetup> {
        lock(&self.open_patch)
            .as_ref()
            .map(|open| open.setup.clone())
    }

    // rom-onboarding:
    /// Patches the checked ROM into the open patch's output, the same run the supervisor's Patch step makes.
    async fn rom_patch(&self) -> Result<(), String> {
        // finished-rom: the website made the ROM, so there is nothing to patch.
        let finished = lock(&self.open_patch)
            .as_ref()
            .filter(|open| game_files::site_step(&open.info.game).is_some())
            .map(|open| open.path.clone());
        if let Some(patch) = finished {
            self.edit_open_patch(&patch, |open| open.patched = true);
            return Ok(());
        }
        let Some(helper) = self.helper.as_ref() else {
            return Err(NO_HELPER_PATCH.to_string());
        };
        let (patch, rom, output) = {
            let open = lock(&self.open_patch);
            let Some(open) = open.as_ref() else {
                return Err(GENERIC_PLAY_ERROR.to_string());
            };
            let RomCheck::Ok(rom) = &open.setup.rom else {
                return Err("pallago lost your ROM. Choose it again.".to_string());
            };
            (open.path.clone(), rom.clone(), self.play_output(open))
        };
        let mut config = helper.running("play.py");
        config.arguments.extend([
            "patch".to_string(),
            patch.to_string_lossy().into_owned(),
            rom.to_string_lossy().into_owned(),
            output.to_string_lossy().into_owned(),
        ]);
        let lines = self.supervisor.run_script(config).await;
        if let Some(error) = play_script_error(&lines) {
            return Err(error);
        }
        // If the player opened another patch meanwhile, that one isn't patched: nothing to mark.
        self.edit_open_patch(&patch, |open| open.patched = true);
        Ok(())
    }

    // rom-onboarding:
    /// Downloads pallago's own RetroArch into its folder, then finds RetroArch again.
    async fn install_retroarch(
        &self,
        report: &(dyn Fn(RecipeProgress) + Send + Sync),
    ) -> Result<(), String> {
        let (Some(build), Some(own_dir)) = (
            self.retroarch_build.as_ref(),
            self.retroarch.own_dir.as_deref(),
        ) else {
            return Err("pallago can't download RetroArch for this computer. Install RetroArch from retroarch.com, then try again.".to_string());
        };
        let _one_at_a_time = self.retroarch_install.lock().await;
        self.refresh_setup();
        if lock(&self.open_patch)
            .as_ref()
            .is_some_and(|open| open.setup.retroarch.is_some())
        {
            return Ok(()); // an earlier install finished while this one waited
        }
        crate::retroarch_install::install(
            &*self.recipe_fetch,
            &*self.recipe_runner,
            self.os,
            build,
            own_dir,
            report,
        )
        .await?;
        self.refresh_setup();
        let found = lock(&self.open_patch)
            .as_ref()
            .is_some_and(|open| open.setup.retroarch.is_some());
        if found {
            Ok(())
        } else {
            Err("pallago couldn't set RetroArch up.".to_string())
        }
    }

    // snes-sni: where SNI lives: its own folder under the data folder.
    fn sni_dir(&self) -> PathBuf {
        self.data_dir.join("sni")
    }

    // snes-sni:
    fn sni_installed(&self) -> bool {
        crate::sni::installed(self.os, &self.sni_dir()).is_some()
    }

    // snes-sni: downloads SNI into its folder, unless an earlier install finished while this one waited.
    async fn install_sni(
        &self,
        report: &(dyn Fn(RecipeProgress) + Send + Sync),
    ) -> Result<(), String> {
        let Some(build) = self.sni_build.as_ref() else {
            return Err(
                "pallago can't download SNI for this computer, so it can't start this game here."
                    .to_string(),
            );
        };
        let _one_at_a_time = self.sni_install.lock().await;
        if self.sni_installed() {
            return Ok(());
        }
        crate::sni::install(
            &*self.recipe_fetch,
            &*self.recipe_runner,
            self.os,
            build,
            &self.sni_dir(),
            report,
        )
        .await
        .map(|_| ())
    }

    async fn play_start(self: &Arc<Self>) {
        let inner = self.clone();
        tokio::spawn(async move { inner.start_play().await });
    }

    async fn start_play(&self) {
        let Some(helper) = self.helper.as_ref() else {
            return;
        };
        let plan = {
            let open = lock(&self.open_patch);
            let Some(open) = open.as_ref() else { return };
            let (RomCheck::Ok(rom), Some(retroarch), Some(core)) =
                (&open.setup.rom, &open.setup.retroarch, &open.setup.core)
            else {
                return;
            };
            PlayPlan {
                patch: open.path.clone(),
                rom: rom.clone(),
                output: self.play_output(open),
                retroarch: retroarch.clone(),
                core: core.clone(),
                network_config: self.data_dir.join("retroarch-network.cfg"),
                address: play_address(&open.info, &open.setup),
                player_name: open.info.player_name.clone(),
                play: helper.running("play.py"),
                bridge: helper.running("../bridge/ra_bizhawk_bridge.py"),
                os: self.os,
                password: open.setup.password.clone(),
                // rom-onboarding:
                config: None,
                // finished-rom: a finished game's ROM was never patched by pallago.
                patched: open.patched || game_files::site_step(&open.info.game).is_some(),
                // own-clients:
                own_game: supported_game(&open.info.game, self.os)
                    .filter(|g| g.link == Link::Own)
                    .map(|_| open.info.game.clone()),
                // rom-games:
                core_options: crate::game_files::core_options(&open.info.game),
                // snes-sni:
                link: supported_game(&open.info.game, self.os).map_or(Link::Bridge, |g| g.link),
                sni_port: crate::sni::PORT,
                // evermore:
                native_client: native_client(
                    self.os,
                    &self.data_dir,
                    &open.info.game,
                    &helper.running("play.py"),
                ),
            }
        };
        // rom-onboarding: pallago's own RetroArch starts from the config pallago writes for it.
        let mut plan = plan;
        if self.retroarch.is_own(&plan.retroarch)
            && let Some(own_dir) = self.retroarch.own_dir.as_deref()
            && let Some(config) = self.retroarch.own_config()
        {
            let written = crate::retroarch_install::write_config(self.os, own_dir, &config);
            if let Err(e) = written {
                eprintln!("pallago: couldn't write RetroArch's config: {e}");
            }
            plan.config = Some(config);
        }
        // snes-sni: SNI runs from its folder with its own home, emptied for each start.
        if plan.link == Link::Sni || plan.native_client.is_some() {
            let sni_dir = self.sni_dir();
            let home = crate::sni::home(&sni_dir);
            crate::sni::reset_home(&home);
            plan.bridge =
                crate::sni::launch_config(&crate::sni::program_path(self.os, &sni_dir), &home);
        }
        self.supervisor.play(plan, self.join_fn()).await;
    }

    /// The tracker's join for a Play press: connect, then poll the session until it answers.
    fn join_fn(&self) -> JoinFn {
        let client = self.client.clone();
        let store = self.store.clone();
        let timeout = self.join_timeout;
        Box::new(
            move |address: String,
                  player: String,
                  password: Option<String>|
                  -> BoxFuture<'static, Option<String>> {
                Box::pin(async move {
                    // flows: already in this room as this player: joining again would only reconnect.
                    if in_room_as(&store, &address, &player) {
                        return None;
                    }
                    let room = address.trim().to_string();
                    let connecting = client.clone();
                    let connect = tokio::spawn(async move {
                        connecting
                            .connect(&address, &player, password.as_deref())
                            .await
                    });
                    let mut waited = Duration::ZERO;
                    // An old connection may still be up at first; once this room was reached, another
                    // room means a newer join replaced this one.
                    let mut begun = false;
                    while waited < timeout {
                        tokio::time::sleep(JOIN_POLL).await;
                        waited += JOIN_POLL;
                        // Read before the state: a connect that has returned did reach its room.
                        begun |= connect.is_finished();
                        let (status, current) = {
                            let state = lock(&store);
                            (state.status.clone(), state.room.clone())
                        };
                        if current != room {
                            if begun {
                                return Some(JOIN_REPLACED.to_string());
                            }
                            continue;
                        }
                        begun = true;
                        match status {
                            ConnectionStatus::Connected => return None,
                            ConnectionStatus::Refused { message } => return Some(message),
                            _ => {}
                        }
                    }
                    // Only our own connection: a newer join may have taken the tracker meanwhile.
                    if lock(&store).room == room {
                        client.disconnect();
                    }
                    Some(ROOM_SILENT.to_string())
                })
            },
        )
    }

    fn set_room_address(&self, address: String) {
        self.edit_play(|open| open.setup.room_address = address);
    }
}

impl Backend for App {
    async fn session(&self) -> SessionView {
        let filter = self.inner.effective_filter();
        session_view(&lock(&self.inner.store), filter)
    }

    async fn set_tracker_filter(&self, filter: TrackerFilter) {
        *lock(&self.inner.filter) = Some(filter);
        self.inner.emit_session();
    }

    async fn look_up_room(&self, input: String) -> Result<RoomLookup, String> {
        self.inner.look_up_room(input).await
    }

    async fn join(&self, target: String, name: String, password: Option<String>) {
        // A new join starts the tracker's filter over, as the former Swift TrackerView did.
        *lock(&self.inner.filter) = None;
        let mine = self.inner.join_generation.fetch_add(1, SeqCst) + 1;
        let inner = self.inner.clone();
        tokio::spawn(async move { inner.join(target, name, password, mine).await });
    }

    async fn disconnect(&self) {
        self.inner.join_generation.fetch_add(1, SeqCst);
        *lock(&self.inner.pending) = None;
        self.inner.client.disconnect();
    }

    async fn recent_rooms(&self) -> Vec<RecentRoom> {
        lock(&self.inner.settings).recent_rooms.clone()
    }

    async fn catalog_games(&self) -> Result<Vec<String>, String> {
        self.inner.catalog_games().await
    }

    async fn game_options(&self, game: String) -> Result<OptionsLayout, String> {
        self.inner.game_options(game).await
    }

    async fn player_name_problem(&self, name: String) -> Option<String> {
        catalog::player_name_problem(&name)
    }

    async fn player_file_draft(&self, game: String) -> Option<PlayerFileDraft> {
        lock(&self.inner.settings).player_files.get(&game).cloned()
    }

    async fn player_file_name(&self, game: String, name: String) -> String {
        catalog::player_file_name(&name, &game)
    }

    async fn player_file_yaml(
        &self,
        game: String,
        name: String,
        values: Map<String, Value>,
    ) -> Result<String, String> {
        let (yaml, _) = self.inner.render_player_file(&game, &name, &values).await?;
        Ok(yaml)
    }

    async fn save_player_file(
        &self,
        game: String,
        name: String,
        values: Map<String, Value>,
        path: String,
    ) -> Result<(), String> {
        self.inner.save_player_file(game, name, values, path).await
    }

    async fn host(&self) -> HostView {
        self.inner.host.view()
    }

    async fn host_add(&self, paths: Vec<String>) {
        let files = paths.into_iter().map(PathBuf::from).collect();
        self.inner.host.add(files).await;
    }

    async fn host_remove(&self, id: String) {
        self.inner.host.remove(&id);
    }

    async fn host_create(&self, route: HostRoute) {
        self.inner.host_create(route);
    }

    async fn host_stop(&self) {
        self.inner.host.stop();
    }

    async fn host_reset(&self) {
        self.inner.host.reset();
    }

    async fn is_patch_file(&self, path: String) -> bool {
        room_link::is_patch_file(Path::new(&path))
    }

    async fn play_open(&self, path: String) -> Result<PlayView, String> {
        self.inner.play_open(path).await
    }

    async fn play_choose_retroarch(&self, path: String) {
        self.inner.play_choose_retroarch(path).await;
    }

    async fn play_install_core(&self) -> Result<(), String> {
        self.inner.play_install_core().await
    }

    async fn play_open_retroarch(&self) -> Result<(), String> {
        self.inner.open_retroarch()
    }

    async fn play_refresh(&self) {
        self.inner.refresh_setup();
    }

    async fn play_choose_rom(&self, path: String) {
        self.inner.play_choose_rom(path).await;
    }

    async fn play_set_room_address(&self, address: String) {
        self.inner.set_room_address(address);
    }

    async fn play_start(&self) {
        self.inner.play_start().await;
    }

    async fn play_stop(&self) {
        self.inner.supervisor.stop();
    }

    // play:
    async fn play_set_password(&self, password: String) {
        self.inner.edit_play(|open| open.setup.password = password);
    }

    // chat:
    async fn say(&self, text: String) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Type a message first.".to_string());
        }
        self.inner.client.say(text.to_string()).await
    }

    // library:
    async fn library(&self) -> api::LibraryView {
        self.inner.library_view()
    }

    async fn library_add_folder(&self, path: String) {
        self.inner.update_settings(|settings| {
            if !settings.rom_folders.contains(&path) {
                settings.rom_folders.push(path);
            }
        });
        self.inner.library_rescan().await;
    }

    async fn library_remove_folder(&self, path: String) {
        self.inner.update_settings(|settings| {
            settings.rom_folders.retain(|folder| *folder != path);
            library::forget_under(
                &mut settings.roms,
                &mut settings.rom_copies,
                Path::new(&path),
            );
        });
        self.inner.library_rescan().await;
    }

    async fn library_rescan(&self) {
        // pc-installed: Steam is read beside the ROM scan, never in its way: a slow library drive
        // must not hold up the ROMs. Its result is its own update.
        let inner = self.inner.clone();
        tokio::spawn(async move { inner.steam_rescan().await });
        self.inner.library_rescan().await;
    }

    // library-frontend:
    async fn library_art(&self, game: String) -> Option<api::Cover> {
        // The IGDB list is tried after the game's own source, and a fresh copy is fetched in the
        // background, so a cover never waits for it.
        if self.inner.covers.first_refresh() {
            let inner = self.inner.clone();
            tokio::spawn(async move {
                inner
                    .covers
                    .refresh(&*inner.art_fetch, &inner.data_dir)
                    .await;
            });
        }
        let _permit = self.inner.art_slots.acquire().await.ok()?;
        for (url, source) in [
            self.inner.library_art_url(&game),
            self.inner
                .covers
                .url(&game)
                .map(|u| (u, api::CoverSource::Igdb)),
        ]
        .into_iter()
        .flatten()
        {
            let dir = self.inner.data_dir.join("art");
            if let Some(image) = crate::library_art::art(&*self.inner.art_fetch, &dir, &url).await {
                return Some(api::Cover { image, source });
            }
        }
        None
    }

    // community:
    async fn community(&self) -> api::CommunityView {
        community_start(&self.inner, false);
        self.inner.community_view()
    }

    async fn community_retry(&self) -> api::CommunityView {
        community_start(&self.inner, true);
        self.inner.community_view()
    }

    async fn community_inspect_file(&self, path: String) -> Result<api::PendingInstall, String> {
        self.inner.community_inspect_file(&path)
    }

    async fn community_install_file(
        &self,
        path: String,
        sha256: String,
    ) -> Result<api::CommunityView, String> {
        let inner = &self.inner;
        let worlds = inner.worlds()?;
        let bytes = read_world_file(Path::new(&path))?;
        if crate::community::sha256_hex(&bytes) != sha256 {
            return Err("That file changed after you chose it. Open it again.".to_string());
        }
        let world = crate::community::inspect(std::io::Cursor::new(&bytes))?;
        let file = crate::community::install(&worlds, &bytes, &world).map_err(|e| {
            eprintln!("pallago: couldn't install {path}: {e}");
            format!("pallago couldn't save the game in {}.", worlds.display())
        })?;
        let record = crate::community::InstalledRecord {
            game: world.game.clone().unwrap_or_else(|| world.package.clone()),
            version: world.version.clone().unwrap_or_default(),
            sha256: crate::community::sha256_hex(&bytes),
            source: crate::community::WorldSource::File { path },
            changed_sha256: None,
            unchecked: false,
        };
        inner.update_settings(|s| {
            s.installed_worlds.insert(file, record);
        });
        community_changed(inner);
        Ok(inner.community_view())
    }

    async fn community_install(&self, id: String) -> Result<api::CommunityView, String> {
        community_install(&self.inner, &id, None).await
    }

    async fn community_install_changed(
        &self,
        id: String,
        version: String,
        sha256: String,
    ) -> Result<api::CommunityView, String> {
        community_install(&self.inner, &id, Some((&version, &sha256))).await
    }

    async fn community_remove(&self, path: String) -> Result<api::CommunityView, String> {
        let inner = &self.inner;
        let path = PathBuf::from(path);
        let parent = path.parent().map(Path::to_path_buf);
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let in_worlds = parent.is_some() && parent == inner.worlds_dir;
        let in_disabled = parent.as_deref() == Some(inner.data_dir.join(DISABLED_WORLDS).as_path());
        let (Some(file), true) = (file, in_worlds || in_disabled) else {
            return Err("pallago only removes games from its own games folder.".to_string());
        };
        if !crate::room_link::is_world_file(&path) {
            return Err("pallago only removes games from its own games folder.".to_string());
        }
        fs::remove_file(&path).map_err(|e| {
            eprintln!("pallago: couldn't remove {}: {e}", path.display());
            format!("pallago couldn't remove {file}.")
        })?;
        if in_worlds {
            let mut removed = None;
            inner.update_settings(|s| removed = s.installed_worlds.remove(&file));
            // A changed-file offer for this world is stale once it's gone.
            if let Some(crate::community::WorldSource::List { id, .. }) = removed.map(|r| r.source)
            {
                let mut state = lock(&inner.community);
                if state.changed.as_ref().is_some_and(|c| c.id == id) {
                    state.changed = None;
                }
            }
        }
        community_changed(inner);
        Ok(inner.community_view())
    }

    async fn community_show_after_dark(&self, on: bool) -> api::CommunityView {
        self.inner.update_settings(|s| s.show_after_dark = on);
        self.inner.emit_community();
        self.inner.community_view()
    }

    async fn community_show_non_games(&self, on: bool) -> api::CommunityView {
        self.inner.update_settings(|s| s.show_non_games = on);
        self.inner.emit_community();
        self.inner.community_view()
    }

    async fn is_world_file(&self, path: String) -> bool {
        room_link::is_world_file(Path::new(&path))
    }

    // overlay:
    async fn overlay(&self) -> OverlayView {
        self.inner.overlay_view()
    }

    async fn overlay_set(&self, on: bool, port: u16) -> OverlayView {
        self.inner.update_settings(|s| {
            s.overlay_on = on;
            s.overlay_port = Some(port);
        });
        overlay_switch(&self.inner).await;
        self.inner.overlay_view()
    }

    async fn overlay_set_widget(&self, widget: String, settings: OverlayWidget) -> OverlayView {
        if WIDGETS.contains(&widget.as_str()) {
            self.inner
                .update_settings(|s| drop(s.overlay_widgets.insert(widget, settings)));
            self.inner.emit_overlay();
        }
        self.inner.overlay_view()
    }

    async fn overlay_preview(&self) -> Result<(), String> {
        overlay_preview(&self.inner)
    }

    async fn overlay_show_recap(&self, show: bool) -> OverlayView {
        overlay::set_recap(&mut lock(&self.inner.store), show);
        self.inner.overlay_tick();
        self.inner.overlay_view()
    }

    async fn overlay_reset_session(&self) {
        overlay::reset(&mut lock(&self.inner.store));
        self.inner.overlay_tick();
    }

    // recipes:
    async fn recipes(&self) -> Vec<RecipeGame> {
        self.recipe_list().await
    }

    async fn recipe_open(&self, id: String) -> Result<RecipeView, String> {
        self.recipe_open_view(id).await
    }

    async fn recipe_choose_folder(&self, id: String, path: String) -> Result<RecipeView, String> {
        self.recipe_folder(id, path).await
    }

    async fn recipe_prepare(&self, id: String) -> Result<RecipePlan, String> {
        self.recipe_plan(id).await
    }

    async fn recipe_install(&self, id: String) -> Result<RecipeView, String> {
        self.recipe_set_up(id).await
    }

    async fn recipe_remove(&self, id: String) -> Result<RecipeRemoval, String> {
        self.recipe_take_out(id).await
    }

    async fn recipe_play(
        &self,
        id: String,
        address: String,
        slot: String,
        password: String,
    ) -> Result<RecipeView, String> {
        self.recipe_start(id, address, slot, password).await
    }

    async fn recipe_delete_leftovers(&self, id: String) -> Result<RecipeRemoval, String> {
        self.recipe_tidy(id).await
    }

    async fn recipe_keep_leftovers(&self, id: String) -> Result<RecipeView, String> {
        self.recipe_keep(id).await
    }

    // twitch:
    async fn twitch(&self) -> api::TwitchView {
        self.inner.twitch.view()
    }
    async fn twitch_connect(&self) -> api::TwitchView {
        self.inner.twitch.connect().await;
        self.inner.twitch.view()
    }
    async fn twitch_cancel_connect(&self) -> api::TwitchView {
        self.inner.twitch.cancel_connect().await;
        self.inner.twitch.view()
    }
    async fn twitch_disconnect(&self) -> api::TwitchView {
        self.inner.twitch.disconnect().await;
        self.inner.twitch.view()
    }
    async fn twitch_start(&self, question: api::TwitchQuestion) -> api::TwitchView {
        self.inner.twitch.start_question(question).await;
        self.inner.twitch.view()
    }
    async fn twitch_cancel(&self) -> api::TwitchView {
        self.inner.twitch.cancel().await;
        self.inner.twitch.view()
    }
    async fn twitch_set_auto(&self, question: api::TwitchQuestion, on: bool) -> api::TwitchView {
        self.inner.twitch.set_auto(question, on).await;
        self.inner.twitch.view()
    }
    async fn twitch_set_settings(&self, settings: api::PredictionSettings) -> api::TwitchView {
        self.inner.twitch.set_settings(settings).await;
        self.inner.twitch.view()
    }
    async fn twitch_pause(&self, paused: bool) -> api::TwitchView {
        self.inner.twitch.pause(paused).await;
        self.inner.twitch.view()
    }

    // flows: State also arrives as `Event::Start`.
    async fn games(&self) -> Vec<SavedGame> {
        self.flows_games().await
    }

    async fn runs_sort(&self) -> api::RunsSort {
        lock(&self.inner.settings).runs_sort
    }

    async fn set_runs_sort(&self, sort: api::RunsSort) {
        self.inner.update_settings(|s| s.runs_sort = sort);
    }

    async fn game_new(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_game_new(game, recipe, name, values, title).await
    }

    async fn game_start(&self, id: String) -> Result<(), String> {
        self.flows_game_start(id).await
    }

    async fn game_answer(&self, yes: bool) {
        self.flows_game_answer(yes).await
    }

    async fn game_cancel(&self) {
        self.flows_game_cancel().await
    }

    async fn game_forget(&self, id: String) -> Result<(), String> {
        self.flows_game_forget(id).await
    }

    async fn game_start_view(&self) -> Option<StartView> {
        self.flows_game_start_view().await
    }

    async fn game_save_settings(&self, id: String, path: String) -> Result<(), String> {
        self.flows_game_save_settings(id, path).await
    }
    // invited:
    async fn invite_look_up(&self, input: String) -> Result<RoomLookup, String> {
        self.flows_invite_look_up(input).await
    }
    async fn game_join(
        &self,
        target: String,
        name: String,
        game: String,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_game_join(target, name, game, title).await
    }
    async fn game_join_file(
        &self,
        path: String,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_game_join_file(path, title).await
    }
    async fn game_rename(&self, id: String, title: String) -> Result<SavedGame, String> {
        self.flows_game_rename(id, title).await
    }
    async fn game_set_password(&self, id: String, password: String) -> Result<(), String> {
        self.flows_game_set_password(id, password).await
    }
    async fn game_add_file(&self, id: String, path: String) -> Result<(), String> {
        self.flows_game_add_file(id, path).await
    }
    // finished-rom:
    async fn site_files(&self, game: String, paths: Vec<String>) -> Result<api::SiteFiles, String> {
        self.flows_site_files(game, paths).await
    }
    async fn game_new_from_site(
        &self,
        game: String,
        rom: String,
        settings: String,
        friends: bool,
        title: Option<String>,
    ) -> Result<api::SavedGame, String> {
        self.flows_game_new_from_site(game, rom, settings, friends, title)
            .await
    }
    // friends:
    async fn friends_new(
        &self,
        game: String,
        recipe: Option<String>,
        name: String,
        values: Map<String, Value>,
        title: Option<String>,
    ) -> Result<SavedGame, String> {
        self.flows_friends_new(game, recipe, name, values, title)
            .await
    }
    async fn friends_add(&self, id: String, path: String) -> Result<SavedGame, String> {
        self.flows_friends_add(id, path).await
    }
    async fn friends_remove(&self, id: String, name: String) -> Result<SavedGame, String> {
        self.flows_friends_remove(id, name).await
    }
    async fn friends_start(&self, id: String, website: bool) -> Result<(), String> {
        self.flows_friends_start(id, website).await
    }
    // runfix-flow:
    async fn game_launch(&self, id: String) -> Result<(), String> {
        self.flows_game_launch(id).await
    }
}

// recipes:
#[path = "app_recipes.rs"]
mod recipes;
use crate::api::{RecipeGame, RecipePlan, RecipeRemoval, RecipeView};
// flows:
#[path = "flows.rs"]
mod flows;
use crate::api::{SavedGame, StartView};

// twitch:
#[path = "app_twitch.rs"]
mod twitch_glue;

// overlay:
#[derive(Default)]
struct OverlayRuntime {
    assets: Option<Arc<dyn OverlayAssets>>,
    server: Option<OverlayServer>,
    error: Option<String>,
    /// What the pages show now: the last snapshot sent, or Preview's fake room.
    shown: Option<overlay::Snapshot>,
    previewing: bool,
    /// Numbers Previews, so one that was cut short never sends into the next.
    preview_run: u64,
    /// Numbers item events, real and Preview's alike.
    next_item: u64,
}

const OVERLAY_PREVIEW_OFF: &str = "Turn the overlay on to preview it.";
const OVERLAY_NO_PAGES: &str = "This copy of pallago has no overlay pages to serve.";

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Inner {
    fn overlay_choice(&self) -> (bool, u16) {
        let settings = lock(&self.settings);
        (
            settings.overlay_on,
            settings.overlay_port.unwrap_or(DEFAULT_PORT),
        )
    }

    fn overlay_view(&self) -> OverlayView {
        let (on, port) = self.overlay_choice();
        let widgets = lock(&self.settings).overlay_widgets.clone();
        let recap = lock(&self.store).overlay.recap;
        let runtime = lock(&self.overlay);
        OverlayView {
            on,
            running: runtime.server.is_some(),
            port: runtime.server.as_ref().map_or(port, OverlayServer::port),
            error: runtime.error.clone(),
            widgets,
            recap,
            previewing: runtime.previewing,
        }
    }

    fn emit_overlay(&self) {
        self.sink.emit(Event::Overlay(self.overlay_view()));
    }

    /// After any change to the session: follows the stuck clock and sends the pages what changed.
    fn overlay_tick(&self) {
        let recap_changed = {
            let mut runtime = lock(&self.overlay);
            let (items, next) = {
                let mut state = lock(&self.store);
                overlay::observe(&mut state, now_ms());
                // Preview's fake room stays on the pages until it ends with a fresh snapshot;
                // real items wait in the outbox until then.
                if runtime.previewing {
                    return;
                }
                (overlay::take_items(&mut state), overlay::snapshot(&state))
            };
            let recap_changed = runtime
                .shown
                .as_ref()
                .is_some_and(|s| s.recap != next.recap);
            let mut events: Vec<FeedEvent> = Vec::new();
            for item in items {
                runtime.next_item += 1;
                events.push(FeedEvent::Item {
                    id: runtime.next_item,
                    item,
                });
            }
            events.extend(match &runtime.shown {
                Some(shown) => overlay::changes(shown, &next),
                None => vec![FeedEvent::Snapshot(next.clone())],
            });
            if let Some(server) = &runtime.server {
                for event in &events {
                    server.send(event.sse());
                }
            }
            runtime.shown = Some(next);
            recap_changed
        };
        if recap_changed {
            self.emit_overlay();
        }
    }

    /// The snapshot frame for a page that connects to the feed.
    fn overlay_snapshot_frame(&self) -> String {
        let shown = lock(&self.overlay).shown.clone();
        let snapshot = shown.unwrap_or_else(|| overlay::snapshot(&lock(&self.store)));
        FeedEvent::Snapshot(snapshot).sse()
    }
}

/// Starts, moves or stops the server to match the saved choice. Leaves `error` set when it can't
/// start. Ends a Preview in progress.
async fn overlay_switch(inner: &Arc<Inner>) {
    let _one_at_a_time = inner.overlay_switching.lock().await;
    let (on, port) = inner.overlay_choice();
    let mut cut_preview = false;
    let old = {
        let mut runtime = lock(&inner.overlay);
        let same = runtime
            .server
            .as_ref()
            .is_some_and(|s| on && (port == 0 || s.port() == port));
        if same {
            None
        } else {
            if runtime.previewing {
                runtime.previewing = false;
                // Forget the fake room, so pages that connect next get the real one.
                runtime.shown = None;
                cut_preview = true;
            }
            runtime.error = None;
            Some(runtime.server.take())
        }
    };
    let Some(old) = old else {
        inner.emit_overlay();
        return;
    };
    if let Some(server) = old {
        server.shutdown().await;
    }
    if on {
        let weak = Arc::downgrade(inner);
        let snapshot: SnapshotFrame = Arc::new(move || {
            weak.upgrade()
                .map(|inner| inner.overlay_snapshot_frame())
                .unwrap_or_default()
        });
        let mut runtime = lock(&inner.overlay);
        match runtime.assets.clone() {
            None => runtime.error = Some(OVERLAY_NO_PAGES.to_string()),
            Some(assets) => match OverlayServer::start(port, assets, snapshot) {
                Ok(server) => runtime.server = Some(server),
                Err(message) => runtime.error = Some(message),
            },
        }
    }
    if cut_preview {
        // Sends the real items that waited during Preview.
        inner.overlay_tick();
    }
    inner.emit_overlay();
}

/// Sends Preview's fake room and its events, then the real snapshot. Statistics are never touched.
fn overlay_preview(inner: &Arc<Inner>) -> Result<(), String> {
    let script = {
        let mut runtime = lock(&inner.overlay);
        let Some(server) = &runtime.server else {
            return Err(OVERLAY_PREVIEW_OFF.to_string());
        };
        if runtime.previewing {
            return Ok(());
        }
        let (room, script) = overlay::preview_script(now_ms());
        server.send(FeedEvent::Snapshot(room.clone()).sse());
        runtime.shown = Some(room);
        runtime.previewing = true;
        runtime.preview_run += 1;
        (runtime.preview_run, script)
    };
    let (run, script) = script;
    let ours = move |runtime: &OverlayRuntime| runtime.previewing && runtime.preview_run == run;
    inner.emit_overlay();
    let inner = inner.clone();
    tokio::spawn(async move {
        for (wait, event) in script {
            tokio::time::sleep(wait).await;
            let mut runtime = lock(&inner.overlay);
            if !ours(&runtime) {
                return;
            }
            let event = match event {
                FeedEvent::Item { item, .. } => {
                    runtime.next_item += 1;
                    FeedEvent::Item {
                        id: runtime.next_item,
                        item,
                    }
                }
                FeedEvent::Recap(visible) => {
                    if let Some(shown) = runtime.shown.as_mut() {
                        shown.recap = visible;
                    }
                    FeedEvent::Recap(visible)
                }
                other => other,
            };
            if let Some(server) = &runtime.server {
                server.send(event.sse());
            }
        }
        {
            let mut runtime = lock(&inner.overlay);
            if !ours(&runtime) {
                return;
            }
            runtime.previewing = false;
            // With nothing shown, the next tick sends the whole real snapshot.
            runtime.shown = None;
        }
        inner.overlay_tick();
        inner.emit_overlay();
    });
    Ok(())
}

// library:
impl Inner {
    // snes-sni: the ROM pallago found for each game, for worlds that read theirs while generating.
    fn found_roms(&self) -> std::collections::BTreeMap<String, PathBuf> {
        let roms = lock(&self.settings).roms.clone();
        let library = lock(&self.library);
        library::found_roms(library.games.as_deref().unwrap_or_default(), &roms)
    }

    // game-info: the games with a recipe, which the PC list shows.
    fn recipe_game_names(&self) -> std::collections::BTreeSet<String> {
        self.recipe_texts
            .iter()
            .filter_map(|t| serde_json::from_str::<serde_json::Value>(t).ok())
            .filter_map(|v| v.get("game")?.as_str().map(str::to_string))
            .collect()
    }

    fn library_view(&self) -> api::LibraryView {
        let (folders, roms, copies, patches) = {
            let settings = lock(&self.settings);
            (
                settings.rom_folders.clone(),
                settings.roms.clone(),
                settings.rom_copies.clone(),
                settings.recent_patches.clone(),
            )
        };
        let mut view = library::view(
            &lock(&self.library),
            &self.recipe_game_names(),
            &folders,
            &roms,
            &copies,
            &patches,
            self.os,
        );
        view.steam = lock(&self.steam).clone();
        view
    }

    /// pc-installed: reads Steam's records of what it installed again, then shows the Library.
    async fn steam_rescan(&self) {
        let scan = self.steam_scan.clone();
        let steam = tokio::task::spawn_blocking(move || scan())
            .await
            .unwrap_or_default();
        *lock(&self.steam) = steam;
        self.emit_library();
    }

    fn emit_library(&self) {
        self.sink.emit(Event::Library(self.library_view()));
    }

    /// Fetches the game list once, then scans the folders off the async threads. One scan at a
    /// time: a call while one runs only asks it to run once more.
    async fn library_rescan(&self) {
        if !lock(&self.library).begin() {
            return;
        }
        self.emit_library();
        loop {
            let games = lock(&self.library).games.clone();
            let games = match games {
                Some(games) => Ok(games),
                None => match self.library_run.as_ref() {
                    None => Err(library::NO_HELPER.to_string()),
                    Some(run) => {
                        library::rom_games(run, self.catalog_cache("roms-3.json").as_deref())
                            .await
                            .map_err(|e| {
                                eprintln!("pallago: couldn't list the Library's games: {e:?}");
                                e.message()
                            })
                    }
                },
            };
            match games {
                Ok(games) => {
                    let targets = library::targets(&games);
                    let folders: Vec<PathBuf> = lock(&self.settings)
                        .rom_folders
                        .iter()
                        .map(PathBuf::from)
                        .collect();
                    let copies_dir = self.data_dir.join("roms");
                    let cache_file = self.data_dir.join("rom-scan.json");
                    let (tx, mut progress) = tokio::sync::mpsc::unbounded_channel();
                    let mut task = tokio::task::spawn_blocking(move || {
                        let cache = library::ScanCache::load(&cache_file);
                        let (scan, cache) =
                            library::scan(&folders, &targets, cache, |done, total| {
                                if done % library::PROGRESS_EVERY == 0 || done == total {
                                    let _ = tx.send((done, total));
                                }
                            });
                        if let Err(e) = cache.save(&cache_file) {
                            eprintln!("pallago: couldn't save the ROM scan cache: {e}");
                        }
                        let found = library::resolve(scan.found, &targets, &copies_dir);
                        (found, scan.unrecognised)
                    });
                    let (found, unrecognised) = loop {
                        tokio::select! {
                            Some((done, total)) = progress.recv() => {
                                let mut state = lock(&self.library);
                                state.scan_done = done;
                                state.scan_total = total;
                                drop(state);
                                self.emit_library();
                            }
                            result = &mut task => break result.unwrap_or_default(),
                        }
                    };
                    self.update_settings(|settings| {
                        library::remember(
                            &mut settings.roms,
                            &mut settings.rom_copies,
                            &found,
                            &settings.rom_folders,
                        )
                    });
                    // smz3: a game built from several ROMs gets its base ROM once all are found.
                    let mut builds = Vec::new();
                    self.update_settings(|settings| {
                        builds = library::builds(
                            &games,
                            &mut settings.roms,
                            &self.data_dir.join("roms"),
                        );
                    });
                    for build in builds {
                        self.build_base(build).await;
                    }
                    let mut state = lock(&self.library);
                    state.games = Some(games);
                    state.error = None;
                    state.unrecognised = unrecognised;
                }
                Err(message) => lock(&self.library).error = Some(message),
            }
            if !lock(&self.library).finish() {
                break;
            }
        }
        self.emit_library();
    }

    // smz3:
    /// Builds a base ROM from its parts with Archipelago's own code, and remembers it only when its
    /// MD5 is the one the game's patches need.
    async fn build_base(&self, build: library::Build) {
        let Some(helper) = self.helper.as_ref() else {
            return;
        };
        let mut config = helper.running("play.py");
        config
            .arguments
            .extend(["base".to_string(), build.game.clone()]);
        config
            .arguments
            .extend(build.parts.iter().map(|p| p.to_string_lossy().into_owned()));
        config
            .arguments
            .push(build.output.to_string_lossy().into_owned());
        let lines = self.supervisor.run_script(config).await;
        if let Some(error) = play_script_error(&lines) {
            eprintln!("pallago: couldn't build {}'s ROM: {error}", build.game);
            return;
        }
        if !library::has_md5(&build.output, &build.md5) {
            eprintln!(
                "pallago: {}'s built ROM isn't the one its patches need",
                build.game
            );
            let _ = fs::remove_file(&build.output);
            return;
        }
        let path = build.output.to_string_lossy().into_owned();
        self.update_settings(|settings| {
            settings.roms.insert(library::rom_key(&build.md5), path);
        });
    }

    // library-frontend:
    /// The cover's own source: a game in the scanned list is a ROM game; any other game comes from its
    /// bundled recipe's Steam app. A game with neither (a community game, say) has none here.
    fn library_art_url(&self, game: &str) -> Option<(String, api::CoverSource)> {
        let platform = lock(&self.library)
            .games
            .iter()
            .flatten()
            .find(|g| g.game == game)
            .map(|g| library::platform_of(&g.rom_file_ending));
        match platform {
            Some(platform) => {
                let url = crate::library_art::rom_art_url(game, platform)?;
                Some((url, api::CoverSource::Libretro))
            }
            None => self
                .recipe_texts
                .iter()
                .filter_map(|text| crate::recipe::parse(text, self.os).ok())
                .find(|recipe| recipe.game == game)?
                .steam_app
                .map(|app| {
                    (
                        crate::library_art::steam_art_url(app),
                        api::CoverSource::Steam,
                    )
                }),
        }
    }
}

// community:
/// Where Pallago moves `.apworld` files that would stop Archipelago loading any game.
const DISABLED_WORLDS: &str = "worlds-disabled";
/// How long the community list saved on disk is used before it is downloaded again.
const INDEX_FRESH: Duration = Duration::from_secs(24 * 60 * 60);
const NO_ARCHIPELAGO: &str =
    "pallago's copy of Archipelago isn't installed, so it can't add games.";

#[derive(Default)]
struct CommunityState {
    /// None until the Community screen first asks.
    index: Option<IndexState>,
    /// What Archipelago made of the installed worlds; None until checked.
    loads: Option<Vec<catalog::InstalledLoad>>,
    /// Archipelago's own worlds' package names: the list leaves them out, since a file of the same
    /// name is never used. Empty until the game list ran.
    builtin: Vec<String>,
    checking: bool,
    busy: Option<String>,
    /// Bumped by every install and remove, so a check that started before one runs again.
    generation: u64,
    /// The last install from the list found a changed file; cleared by the next install.
    changed: Option<api::ChangedWorld>,
}

enum IndexState {
    Loading,
    Ready {
        releases: Vec<crate::community::Release>,
        fetched_at: u64,
        stale: bool,
    },
    Failed(String),
}

fn read_world_file(path: &Path) -> Result<Vec<u8>, String> {
    let too_big = fs::metadata(path).is_ok_and(|m| m.len() > crate::community::MAX_WORLD_SIZE);
    if too_big {
        return Err("That file is too big to be a game for Archipelago.".to_string());
    }
    fs::read(path).map_err(|_| "pallago couldn't read that file.".to_string())
}

fn unix_seconds(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Starts what the Community screen needs and hasn't got: the list (again, when `reload`), and
/// Archipelago's view of the installed worlds.
fn community_start(inner: &Arc<Inner>, reload: bool) {
    let (load_index, check) = {
        let mut state = lock(&inner.community);
        let load_index = match state.index {
            None => true,
            Some(IndexState::Loading) => false,
            Some(_) => reload,
        };
        if load_index {
            state.index = Some(IndexState::Loading);
        }
        let check = state.loads.is_none() && !state.checking && inner.catalog.is_some();
        if check {
            state.checking = true;
        }
        (load_index, check)
    };
    if load_index {
        let inner = inner.clone();
        tokio::spawn(async move {
            let index = inner.load_index(reload).await;
            lock(&inner.community).index = Some(index);
            inner.emit_community();
        });
    }
    if check {
        let inner = inner.clone();
        tokio::spawn(async move {
            inner.emit_community();
            loop {
                let generation = lock(&inner.community).generation;
                let _ = inner.catalog_games().await;
                let mut state = lock(&inner.community);
                if state.generation == generation {
                    state.checking = false;
                    state.loads.get_or_insert_default();
                    break;
                }
            }
            inner.emit_community();
        });
    }
}

/// After an install or remove: the player file's options, the Library and the Community screen
/// all read the worlds again (the catalog's cache key already follows the files).
fn community_changed(inner: &Arc<Inner>) {
    lock(&inner.options).clear();
    lock(&inner.library).games = None;
    {
        let mut state = lock(&inner.community);
        state.loads = None;
        state.generation += 1;
    }
    let library = inner.clone();
    tokio::spawn(async move { library.library_rescan().await });
    community_start(inner, false);
    inner.emit_community();
}

/// Installs the listed world `id`, or, with `anyway` (version and SHA-256 the player confirmed),
/// its changed file that didn't match the list.
async fn community_install(
    inner: &Arc<Inner>,
    id: &str,
    anyway: Option<(&str, &str)>,
) -> Result<api::CommunityView, String> {
    use crate::community::{Changed, DownloadError, Release, WorldSource};
    let worlds = inner.worlds()?;
    let release = match &lock(&inner.community).index {
        Some(IndexState::Ready { releases, .. }) => releases.iter().find(|r| r.id == id).cloned(),
        _ => None,
    }
    .ok_or_else(|| {
        "That game isn't on the community list any more. Reload the list.".to_string()
    })?;
    let from_list = |r: &crate::community::InstalledRecord| matches!(&r.source, WorldSource::List { id: i, .. } if i == id);
    // The version installed from the list, so a fallback never reinstalls or downgrades it.
    let installed = lock(&inner.settings)
        .installed_worlds
        .values()
        .find(|r| from_list(r))
        .map(|r| r.version.clone())
        .filter(|v| !v.is_empty());
    let offer = {
        let mut state = lock(&inner.community);
        if let Some(game) = &state.busy {
            return Err(format!(
                "pallago is still installing {game}. Try again when it's done."
            ));
        }
        // Installing anyway takes only the file pallago warned about, by its offer.
        let offered = anyway.is_none_or(|(version, sha256)| {
            state
                .changed
                .as_ref()
                .is_some_and(|c| c.id == id && c.version == version && c.sha256 == sha256)
        });
        if !offered {
            return Err(format!(
                "That isn't the changed file of {} that pallago warned about. Install it again from the community list.",
                release.game
            ));
        }
        state.busy = Some(release.game.clone());
        state.changed.take()
    };
    inner.emit_community();
    let changed_world =
        |changed: Changed, installed: Option<String>, message: String| api::ChangedWorld {
            id: release.id.clone(),
            game: release.game.clone(),
            version: release.version.clone(),
            repo: release.repo.clone(),
            sha256: changed.sha256,
            size: changed.size,
            installed,
            message,
        };
    enum Outcome {
        Installed(String, Vec<u8>, Box<Release>, Option<Changed>),
        /// Nothing newer than the installed version matched, so it stays.
        Kept(Changed),
    }
    let result = async {
        let (bytes, chosen, changed) = match anyway {
            None => match crate::community::download(
                inner.community_fetch.as_ref(),
                &release,
                installed.as_deref(),
            )
            .await
            {
                Ok(d) => (d.bytes, d.release, d.changed),
                Err((_, Some(c))) if installed.is_some() => return Ok(Outcome::Kept(c)),
                Err((message, changed)) => {
                    lock(&inner.community).changed =
                        changed.map(|c| changed_world(c, None, message.clone()));
                    return Err(message);
                }
            },
            Some((version, sha256)) => match crate::community::download_changed(
                inner.community_fetch.as_ref(),
                &release,
                version,
                sha256,
            )
            .await
            {
                Ok((bytes, chosen)) => (bytes, chosen, None),
                Err(DownloadError::Mismatch) => {
                    return Err(format!(
                        "{} {version} changed again after you confirmed, so pallago didn't install it.",
                        release.game
                    ));
                }
                Err(other) => {
                    // Not used: the player can try again from the same notice.
                    lock(&inner.community).changed = offer.clone();
                    return Err(other.message());
                }
            },
        };
        let world = crate::community::inspect(std::io::Cursor::new(&bytes))?;
        if anyway.is_some() && world.package != release.id {
            return Err(format!(
                "That file isn't the game the community list names as {}, so pallago didn't install it.",
                release.game
            ));
        }
        let file = crate::community::install(&worlds, &bytes, &world).map_err(|e| {
            eprintln!("pallago: couldn't install {}: {e}", release.id);
            format!(
                "pallago couldn't save {} in {}.",
                release.game,
                worlds.display()
            )
        })?;
        Ok(Outcome::Installed(file, bytes, Box::new(chosen), changed))
    }
    .await;
    lock(&inner.community).busy = None;
    let (file, bytes, chosen, changed) = match result {
        Ok(Outcome::Installed(file, bytes, chosen, changed)) => (file, bytes, chosen, changed),
        Ok(Outcome::Kept(changed)) => {
            let kept = installed.unwrap_or_default();
            // The changed version isn't offered as an update until its list entry changes.
            inner.update_settings(|s| {
                for record in s.installed_worlds.values_mut().filter(|r| from_list(r)) {
                    record.changed_sha256 = Some(release.sha256.clone());
                }
            });
            let message = format!(
                "{} {} was changed after it was listed, so pallago kept {kept}.",
                release.game, release.version
            );
            lock(&inner.community).changed = Some(changed_world(changed, Some(kept), message));
            inner.emit_community();
            return Ok(inner.community_view());
        }
        Err(message) => {
            inner.emit_community();
            return Err(message);
        }
    };
    let source = WorldSource::List {
        id: release.id.clone(),
        repo: release.repo.clone(),
    };
    // The same world under another file name (its package was renamed) would be ignored.
    let older: Vec<String> = lock(&inner.settings)
        .installed_worlds
        .iter()
        .filter(|(name, r)| {
            // Only plain file names: settings.json is the player's to edit.
            **name != file
                && Path::new(name.as_str()).file_name() == Some(std::ffi::OsStr::new(name.as_str()))
                && room_link::is_world_file(Path::new(name.as_str()))
                && from_list(r)
        })
        .map(|(name, _)| name.clone())
        .collect();
    for name in &older {
        let _ = fs::remove_file(worlds.join(name));
    }
    inner.update_settings(|s| {
        for name in &older {
            s.installed_worlds.remove(name);
        }
        s.installed_worlds.insert(
            file,
            crate::community::InstalledRecord {
                game: release.game.clone(),
                version: chosen.version.clone(),
                sha256: crate::community::sha256_hex(&bytes),
                source,
                changed_sha256: changed.is_some().then(|| release.sha256.clone()),
                unchecked: anyway.is_some(),
            },
        );
    });
    lock(&inner.community).changed = changed.map(|c| {
        let message = format!(
            "{} {} was changed after it was listed, so pallago installed {} instead.",
            release.game, release.version, chosen.version
        );
        changed_world(c, Some(chosen.version.clone()), message)
    });
    community_changed(inner);
    Ok(inner.community_view())
}

impl Inner {
    fn worlds(&self) -> Result<PathBuf, String> {
        self.worlds_dir
            .clone()
            .ok_or_else(|| NO_ARCHIPELAGO.to_string())
    }

    /// A catalog cache file named for the Archipelago version and the installed worlds.
    fn catalog_cache(&self, name: &str) -> Option<PathBuf> {
        let version = self.ap_version.as_ref()?;
        let key = match &self.worlds_dir {
            Some(worlds) => {
                crate::community::worlds_key(worlds, &self.data_dir.join(DISABLED_WORLDS))
            }
            None => "none".to_string(),
        };
        Some(
            self.data_dir
                .join("cache")
                .join("catalog")
                .join(version)
                .join(key)
                .join(name),
        )
    }

    /// The game list; also notes which installed worlds loaded, for the Community screen.
    async fn catalog_games(&self) -> Result<Vec<String>, String> {
        let reply = self
            .catalog()?
            // recipes, game-info, community: a new name, so a list cached before it carried world versions,
            // descriptions or built-in worlds is asked again.
            .games(self.catalog_cache("games-4.json").as_deref())
            .await
            .map_err(|e| e.message())?;
        let mut community = lock(&self.community);
        community.loads = Some(reply.installed);
        community.builtin = reply.builtin;
        drop(community);
        Ok(reply.games)
    }

    /// The community list: the copy on disk while it is less than a day old (unless `reload`),
    /// else a fresh download, falling back to that copy, marked stale, when the download fails.
    async fn load_index(&self, reload: bool) -> IndexState {
        let Some(version) = self.ap_version.clone() else {
            return IndexState::Failed(NO_ARCHIPELAGO.to_string());
        };
        let cache = self
            .data_dir
            .join("cache")
            .join("community")
            .join("index.json");
        let saved = fs::read(&cache)
            .ok()
            .and_then(|body| crate::community::releases(&body, &version).ok())
            .map(|releases| {
                let modified = fs::metadata(&cache).and_then(|m| m.modified()).ok();
                (releases, modified)
            });
        if let Some((releases, modified)) = saved.as_ref().filter(|_| !reload) {
            let state = IndexState::Ready {
                releases: releases.clone(),
                fetched_at: modified.map_or(0, unix_seconds),
                stale: false,
            };
            let fresh = modified
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|age| age < INDEX_FRESH);
            if fresh {
                return state;
            }
            // Shown at once while a newer one downloads.
            lock(&self.community).index = Some(state);
            self.emit_community();
        }
        let fetched = match self
            .community_fetch
            .get(crate::community::INDEX_URL.to_string())
            .await
        {
            Ok((200, body)) => Some(body),
            _ => None,
        };
        if let Some(body) = fetched {
            return match crate::community::releases(&body, &version) {
                Ok(releases) => {
                    // A list that can't be saved only costs the offline fallback.
                    let _ = fs::create_dir_all(cache.parent().unwrap_or(&self.data_dir));
                    let _ = fs::write(&cache, &body);
                    IndexState::Ready {
                        releases,
                        fetched_at: unix_seconds(std::time::SystemTime::now()),
                        stale: false,
                    }
                }
                Err(message) => IndexState::Failed(message),
            };
        }
        match saved {
            Some((releases, modified)) => IndexState::Ready {
                releases,
                fetched_at: modified.map_or(0, unix_seconds),
                stale: true,
            },
            None => IndexState::Failed(
                "Couldn't download the community list. Check your connection and try again."
                    .to_string(),
            ),
        }
    }

    fn community_inspect_file(&self, path: &str) -> Result<api::PendingInstall, String> {
        let worlds = self.worlds()?;
        let bytes = read_world_file(Path::new(path))?;
        let world = crate::community::inspect(std::io::Cursor::new(&bytes))?;
        let target = worlds.join(format!("{}.apworld", world.package));
        let replaces = target.exists().then(|| {
            let name = target.file_name().unwrap_or_default().to_string_lossy();
            lock(&self.settings)
                .installed_worlds
                .get(name.as_ref())
                .map(|r| r.version.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| crate::community::inspect_path(&target).ok()?.version)
                .unwrap_or_default()
        });
        Ok(api::PendingInstall {
            sha256: crate::community::sha256_hex(&bytes),
            game: world.game.unwrap_or(world.package),
            version: world.version,
            file: Path::new(path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            replaces,
        })
    }

    fn emit_community(&self) {
        self.sink.emit(Event::Community(self.community_view()));
    }

    fn community_view(&self) -> api::CommunityView {
        use crate::community::{WorldSource, inspect_path, version_key, world_files};
        let (records, show_after_dark, show_non_games) = {
            let settings = lock(&self.settings);
            (
                settings.installed_worlds.clone(),
                settings.show_after_dark,
                settings.show_non_games,
            )
        };
        let state = lock(&self.community);
        let releases: &[crate::community::Release] = match &state.index {
            Some(IndexState::Ready { releases, .. }) => releases,
            _ => &[],
        };
        let stem = |path: &Path| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let mut installed = Vec::new();
        let mut listed_versions: HashMap<String, String> = HashMap::new();
        let files = self
            .worlds_dir
            .as_deref()
            .map(world_files)
            .unwrap_or_default();
        for path in files {
            let file = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let record = records.get(&file);
            let inspected = inspect_path(&path);
            let load = state.loads.iter().flatten().find(|l| l.file == file);
            let error = match &inspected {
                Err(message) => Some(message.clone()),
                Ok(_) => load.and_then(|l| l.error.clone()),
            };
            let manifest = inspected.as_ref().ok();
            let game = [
                record.map(|r| r.game.clone()),
                load.map(|l| l.game.clone()),
                manifest.and_then(|w| w.game.clone()),
            ]
            .into_iter()
            .flatten()
            .find(|g| !g.is_empty())
            .unwrap_or_else(|| stem(&path));
            let version = record
                .map(|r| r.version.clone())
                .filter(|v| !v.is_empty())
                .or_else(|| manifest.and_then(|w| w.version.clone()));
            let (repo, from_file, list_id) = match record.map(|r| &r.source) {
                Some(WorldSource::List { id, repo }) => {
                    (Some(repo.clone()), None, Some(id.clone()))
                }
                Some(WorldSource::File { path }) => (
                    None,
                    Path::new(path)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned()),
                    None,
                ),
                None => (None, None, None),
            };
            let update = list_id.as_ref().and_then(|id| {
                let newest = releases.iter().find(|r| &r.id == id)?;
                let current = version_key(version.as_deref().unwrap_or(""));
                // A version whose changed file was skipped waits until the list's entry changes.
                let skipped =
                    record.and_then(|r| r.changed_sha256.as_ref()) == Some(&newest.sha256);
                (version_key(&newest.version) > current && !skipped).then(|| newest.version.clone())
            });
            if let Some(id) = &list_id {
                listed_versions.insert(id.clone(), version.clone().unwrap_or_default());
            }
            installed.push(api::InstalledWorld {
                path: path.to_string_lossy().into_owned(),
                name: load
                    .filter(|l| l.error.is_none() && !l.game.is_empty())
                    .map(|l| l.game.clone()),
                game,
                version,
                repo,
                from_file,
                update,
                list_id,
                error,
                unchecked: record.is_some_and(|r| r.unchecked),
            });
        }
        for path in world_files(&self.data_dir.join(DISABLED_WORLDS)) {
            installed.push(api::InstalledWorld {
                game: stem(&path),
                name: None,
                version: None,
                repo: None,
                from_file: None,
                update: None,
                list_id: None,
                unchecked: false,
                error: Some(format!(
                    "{} pallago moved it to {} so your other games still load.",
                    crate::community::NOT_A_WORLD,
                    path.display()
                )),
                path: path.to_string_lossy().into_owned(),
            });
        }
        let list = match &state.index {
            None | Some(IndexState::Loading) => api::CommunityList::Loading,
            Some(IndexState::Failed(message)) => api::CommunityList::Failed {
                message: message.clone(),
            },
            Some(IndexState::Ready {
                fetched_at, stale, ..
            }) => api::CommunityList::Ready {
                worlds: releases
                    .iter()
                    .filter(|r| show_after_dark || !r.after_dark)
                    .filter(|r| show_non_games || !r.non_game)
                    .filter(|r| !r.unready || listed_versions.contains_key(&r.id))
                    // shortcut: the list's id stands in for the file's package name, which is known only after download.
                    .filter(|r| !state.builtin.contains(&r.id))
                    .map(|r| api::ListedWorld {
                        id: r.id.clone(),
                        game: r.game.clone(),
                        description: r.description.clone(),
                        authors: r.authors.clone(),
                        version: r.version.clone(),
                        repo: r.repo.clone(),
                        size: r.size,
                        installed_version: listed_versions.get(&r.id).cloned(),
                    })
                    .collect(),
                fetched_at: *fetched_at,
                stale: *stale,
            },
        };
        api::CommunityView {
            installed,
            list,
            show_after_dark,
            show_non_games,
            busy: state.busy.clone(),
            checking: state.checking,
            changed: state.changed.clone(),
        }
    }
}

/// evermore: a game's native client, from the runtime beside `helper/` (in a dev checkout,
/// `helper/.dev/<client>`, which `build_runtime.py --soeclient-only` builds). It runs in its own
/// folder under the data folder, where it writes its `uuid` file; the app's folder is read-only.
fn native_client(os: Os, data_dir: &Path, game: &str, play: &HelperConfig) -> Option<NativeClient> {
    let file = crate::game_files::find(game).filter(|f| f.needs_sni)?;
    let (client, ready_line) = (file.client.as_deref()?, file.ready_line.clone()?);
    let helper_dir = Path::new(play.arguments.first()?).parent()?;
    let exe = match os {
        Os::Windows => format!("{client}.exe"),
        _ => client.to_string(),
    };
    let bundled = helper_dir.parent()?.join(client).join(&exe);
    let dev = helper_dir.join(".dev").join(client).join(&exe);
    let executable = if !bundled.exists() && dev.exists() {
        dev
    } else {
        bundled
    };
    Some(NativeClient {
        program: HelperConfig {
            executable,
            arguments: Vec::new(),
            working_directory: data_dir.join(client),
            environment: std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
                .collect(),
        },
        ready_line,
        // A packaged app always bundles the client; only a dev checkout can be missing it.
        missing_hint: cfg!(debug_assertions).then(|| {
            format!(
                "The {game} client isn't built in this dev checkout. Run `mise run setup`, then play again."
            )
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{
        ChecklistItem, ChecklistRow, ConnectionStatus as Status, HostPhase, HostRoute, ItemKind,
        Moment, PlayView, RoomPlayer, SessionView, StepState,
    };
    use crate::catalog::CatalogError;
    use crate::play_supervisor::LaunchStep;
    use crate::seams::{BoxFuture, Fetch, FetchError};
    use crate::testing::{
        FakeChannel, FakeConnector, FakeFetch, FakeLauncher, FakeTransport, temp_dir,
    };
    use serde_json::json;
    use std::collections::BTreeMap;
    use std::io::{Cursor, Write};
    // twitch:
    use crate::predictions::RoomLink;
    use crate::testing::{FakeKeychain, FakeTwitch, es_welcome};

    const ROOM_INFO: &str =
        r#"[{"cmd":"RoomInfo","seed_name":"S","password":false,"games":["Pokemon Emerald"]}]"#;
    const DATA_PACKAGE: &str = r#"[{"cmd":"DataPackage","data":{"games":{"Pokemon Emerald":{"item_name_to_id":{"Rare Candy":5},"location_name_to_id":{"A":10,"B":11,"C":12}}}}}]"#;
    const CONNECTED: &str = r#"[{"cmd":"Connected","team":0,"slot":1,"players":[{"team":0,"slot":1,"alias":"Bridge","name":"Bridge"}],"missing_locations":[11,12],"checked_locations":[10],"slot_info":{"1":{"game":"Pokemon Emerald"}}}]"#;
    const REFUSED: &str = r#"[{"cmd":"ConnectionRefused","errors":["InvalidSlot"]}]"#;
    const HANDSHAKE: [&str; 3] = [ROOM_INFO, DATA_PACKAGE, CONNECTED];
    const ROOM_PAGE: &str = "https://archipelago.gg/room/abc";
    const ROOM_STATUS: &str = "https://archipelago.gg/api/room_status/abc";
    const ROOM_STATUS_BODY: &str =
        r#"{"players":[["Bridge","Pokemon Emerald"]],"last_port":38281}"#;
    const ADDRESS: &str = "archipelago.gg:38281";
    const LOOK_UP_MESSAGE: &str = "That doesn't look like a room link. It should look like https://archipelago.gg/room/… or archipelago.gg:38281.";
    const NO_HELPER_CATALOG: &str =
        "pallago's copy of Archipelago isn't installed, so it can't make player files.";
    const NO_HELPER_PATCH: &str = "pallago's helper isn't installed, so it can't read patch files.";
    const CORE_INSTALL_FAILED: &str = "Couldn't install it automatically. Open RetroArch, choose Load Core, then Download a Core, and pick “Nintendo - Game Boy Advance (mGBA)”.";
    const RETROARCH: &str = "/fake/retroarch";
    // library: the MD5 of "library rom".
    const LIBRARY_ROM: &str = "6f2dacf5bcb6d453fb8fc0490f89697f";
    // rom-onboarding: a patch that accepts two base ROMs, like Castlevania - Circle of the Moon.
    const TWOHASH_FIRST: &str = "50a1089600603a94e15ecf287f8d5a1f";
    const TWOHASH_SECOND: &str = "87a1bd6577b6702f97a60fc55772ad74";

    // overlay:
    struct OverlayFiles;

    impl OverlayAssets for OverlayFiles {
        fn get(&self, path: &str) -> Option<(Vec<u8>, String)> {
            (path == "overlay.html").then(|| (b"<main></main>".to_vec(), "text/html".into()))
        }
    }

    async fn overlay_app(dir: &Path) -> (App, Arc<Recorder>) {
        let sink = Recorder::new();
        let app = new_app(dir, None, &sink, &Parts::new(dir));
        app.start_overlay(Arc::new(OverlayFiles)).await;
        (app, sink)
    }

    /// One page's open feed.
    struct Feed(tokio::io::BufReader<tokio::net::TcpStream>);

    impl Feed {
        async fn open(port: u16) -> Feed {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .unwrap();
            let request = format!("GET /feed HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut reader = tokio::io::BufReader::new(stream);
            let mut line = String::new();
            while line != "\r\n" {
                line.clear();
                assert!(reader.read_line(&mut line).await.unwrap() > 0);
            }
            Feed(reader)
        }

        /// The next event's name and payload.
        async fn next(&mut self) -> (String, Value) {
            use tokio::io::AsyncBufReadExt;
            let (mut name, mut data) = (String::new(), Value::Null);
            loop {
                let mut line = String::new();
                assert!(self.0.read_line(&mut line).await.unwrap() > 0, "feed ended");
                let line = line.trim_end();
                if let Some(n) = line.strip_prefix("event: ") {
                    name = n.to_string();
                } else if let Some(d) = line.strip_prefix("data: ") {
                    data = serde_json::from_str(d).unwrap();
                } else if line.is_empty() && !name.is_empty() {
                    return (name, data);
                }
            }
        }
    }

    #[test]
    fn native_client_comes_from_the_runtime_and_runs_in_the_data_folder() {
        let dir = temp_dir("app-native-client");
        let play = |helper: &Path| HelperConfig {
            executable: dir.join("python"),
            arguments: vec![helper.join("play.py").display().to_string()],
            working_directory: dir.clone(),
            environment: BTreeMap::new(),
        };
        let runtime = dir.join("runtime");
        let data = dir.join("data");
        let client = native_client(
            Os::Windows,
            &data,
            "Secret of Evermore",
            &play(&runtime.join("helper")),
        )
        .expect("Secret of Evermore has a native client");
        assert_eq!(
            client.program.executable,
            runtime.join("soeclient").join("soeclient.exe")
        );
        assert_eq!(client.program.working_directory, data.join("soeclient"));
        assert_eq!(client.ready_line, "pallago: the game is running");
        assert_eq!(
            client.missing_hint.is_some(),
            cfg!(debug_assertions),
            "debug builds only"
        );
        if let Some(hint) = &client.missing_hint {
            assert!(hint.starts_with("The Secret of Evermore client"), "{hint}");
        }

        // A dev checkout has no runtime beside helper/, so the client built into helper/.dev is used.
        let helper = dir.join("checkout").join("helper");
        let dev = helper.join(".dev").join("soeclient").join("soeclient");
        std::fs::create_dir_all(dev.parent().unwrap()).unwrap();
        std::fs::write(&dev, "").unwrap();
        let client = native_client(Os::Linux, &data, "Secret of Evermore", &play(&helper)).unwrap();
        assert_eq!(client.program.executable, dev);

        assert!(native_client(Os::Linux, &data, "Zillion", &play(&helper)).is_none());
    }
    #[tokio::test]
    async fn overlay_switch_serves_the_feed_saves_the_choice_and_names_a_port_in_use() {
        let dir = temp_dir("app-overlay-switch");
        let (app, sink) = overlay_app(&dir).await;
        assert!(!app.overlay().await.running, "off until turned on");
        assert_eq!(app.overlay().await.port, DEFAULT_PORT);
        let view = app.overlay_set(true, 0).await;
        assert!(view.running && view.on && view.port != 0);
        assert_eq!(view.error, None);
        let mut feed = Feed::open(view.port).await;
        let (name, data) = feed.next().await;
        assert_eq!(
            (name.as_str(), &data["v"], &data["connected"]),
            ("snapshot", &json!(1), &json!(false))
        );
        let saved = settings::load(&dir.join("settings.json"));
        assert!(saved.overlay_on);

        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy = taken.local_addr().unwrap().port();
        let view = app.overlay_set(true, busy).await;
        assert!(view.on && !view.running);
        assert_eq!(view.port, busy);
        assert!(
            view.error
                .as_deref()
                .unwrap()
                .starts_with(&format!("Port {busy} is already in use"))
        );

        let view = app.overlay_set(false, busy).await;
        assert!(!view.on && !view.running && view.error.is_none());
        let views = lock(&sink.0)
            .iter()
            .filter(|e| matches!(e, Event::Overlay(_)))
            .count();
        assert!(views >= 3, "each switch emits the view");
        app.overlay_set_widget(
            "cards".into(),
            OverlayWidget {
                theme: "plain".into(),
                options: BTreeMap::new(),
            },
        )
        .await;
        app.overlay_set_widget("chat".into(), OverlayWidget::default())
            .await;
        let widgets = settings::load(&dir.join("settings.json")).overlay_widgets;
        assert_eq!(widgets.keys().collect::<Vec<_>>(), ["cards"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_key_item_reaches_the_screens_once_after_the_snapshot() {
        let dir = temp_dir("app-moments");
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &Parts::new(&dir));
        {
            let mut state = lock(&app.inner.store);
            *state = crate::session::make_base();
            crate::session::apply(
                &crate::packets::ServerPacket::PrintJson {
                    kind: Some("ItemSend".into()),
                    data: vec![],
                    receiving: Some(1),
                    item: Some(crate::packets::NetworkItem {
                        item: 5,
                        location: 10,
                        player: 2,
                        flags: 1,
                    }),
                    slot: None,
                    team: None,
                    message: None,
                },
                &mut state,
                0,
            );
        }
        app.inner.on_session_changed();
        let events = lock(&sink.0).clone();
        let session = events
            .iter()
            .position(|e| matches!(e, Event::Session(_)))
            .unwrap();
        let moment = events
            .iter()
            .position(|e| matches!(e, Event::Moment(_)))
            .unwrap();
        assert!(session < moment);
        assert_eq!(
            events[moment],
            Event::Moment(Moment::KeyItem {
                item: "Rare Candy".into(),
                from: "Mara".into(),
                item_kind: ItemKind::Progression,
            })
        );

        app.inner.on_session_changed();
        let moments = lock(&sink.0)
            .iter()
            .filter(|e| matches!(e, Event::Moment(_)))
            .count();
        assert_eq!(moments, 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn session_changes_reach_the_feed_as_events() {
        let dir = temp_dir("app-overlay-events");
        let (app, _sink) = overlay_app(&dir).await;
        let port = app.overlay_set(true, 0).await.port;
        let mut feed = Feed::open(port).await;
        assert_eq!(feed.next().await.0, "snapshot");
        {
            let mut state = lock(&app.inner.store);
            *state = crate::session::make_base();
            crate::session::apply(
                &crate::packets::ServerPacket::PrintJson {
                    kind: Some("ItemSend".into()),
                    data: vec![],
                    receiving: Some(1),
                    item: Some(crate::packets::NetworkItem {
                        item: 5,
                        location: 10,
                        player: 2,
                        flags: 1,
                    }),
                    slot: None,
                    team: None,
                    message: None,
                },
                &mut state,
                0,
            );
        }
        app.inner.on_session_changed();
        let (name, item) = feed.next().await;
        assert_eq!(name, "item");
        assert_eq!(
            (&item["item"], &item["role"], &item["kind"]),
            (
                &json!("Rare Candy"),
                &json!("receiver"),
                &json!("progression")
            )
        );
        let (name, snapshot) = feed.next().await;
        assert_eq!(
            (name.as_str(), &snapshot["connected"]),
            ("snapshot", &json!(true))
        );
        assert_eq!(
            snapshot["stats"]["bestGift"],
            json!({"item": "Rare Candy", "from": "Mara"})
        );

        let view = app.overlay_show_recap(true).await;
        assert!(view.recap);
        assert_eq!(
            feed.next().await,
            ("recap".to_string(), json!({"v": 1, "visible": true}))
        );
        app.overlay_reset_session().await;
        assert_eq!(feed.next().await.0, "players", "send counts start over");
        let (name, stats) = feed.next().await;
        assert_eq!((name.as_str(), &stats["bestGift"]), ("stats", &Value::Null));
        assert_eq!(
            feed.next().await,
            ("recap".to_string(), json!({"v": 1, "visible": false}))
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn preview_plays_fake_events_then_the_real_state_and_leaves_statistics_alone() {
        let dir = temp_dir("app-overlay-preview");
        let (app, _sink) = overlay_app(&dir).await;
        assert_eq!(
            app.overlay_preview().await,
            Err(OVERLAY_PREVIEW_OFF.to_string())
        );
        let port = app.overlay_set(true, 0).await.port;
        let mut feed = Feed::open(port).await;
        let (_, real) = feed.next().await;
        app.overlay_preview().await.unwrap();
        assert!(app.overlay().await.previewing);
        let (name, fake) = feed.next().await;
        assert_eq!(
            (name.as_str(), &fake["preview"]),
            ("snapshot", &json!(true))
        );
        let mut seen = Vec::new();
        let end = loop {
            let (name, data) = feed.next().await;
            if name == "snapshot" {
                break data;
            }
            if name == "item" {
                assert_eq!(data["preview"], json!(true));
            }
            seen.push(name);
        };
        assert_eq!(
            seen,
            [
                "item", "item", "item", "item", "item", "item", "recap", "recap"
            ]
        );
        assert_eq!(end, real, "the real state comes back unchanged");
        assert!(!app.overlay().await.previewing);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The room as `make_base` builds it, plus Mara sending the streamer a Rare Candy.
    fn give_rare_candy(app: &App) {
        let mut state = lock(&app.inner.store);
        *state = crate::session::make_base();
        crate::session::apply(
            &crate::packets::ServerPacket::PrintJson {
                kind: Some("ItemSend".into()),
                data: vec![],
                receiving: Some(1),
                item: Some(crate::packets::NetworkItem {
                    item: 5,
                    location: 10,
                    player: 2,
                    flags: 1,
                }),
                slot: None,
                team: None,
                message: None,
            },
            &mut state,
            0,
        );
    }

    /// Event names up to the next snapshot, and that snapshot.
    async fn until_snapshot(feed: &mut Feed) -> (Vec<(String, Value)>, Value) {
        let mut seen = Vec::new();
        loop {
            let (name, data) = feed.next().await;
            if name == "snapshot" {
                return (seen, data);
            }
            seen.push((name, data));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn preview_keeps_real_items_and_a_switch_ends_it_for_good() {
        let dir = temp_dir("app-overlay-preview-cut");
        let (app, _sink) = overlay_app(&dir).await;
        let port = app.overlay_set(true, 0).await.port;
        let mut feed = Feed::open(port).await;
        feed.next().await;
        app.overlay_preview().await.unwrap();
        assert_eq!(feed.next().await.1["preview"], json!(true));
        give_rare_candy(&app);
        app.inner.on_session_changed();
        let (seen, end) = until_snapshot(&mut feed).await;
        assert_eq!(seen.len(), 9, "Preview's 8 events, then the real item");
        let (name, real) = seen.last().unwrap();
        assert_eq!(
            (name.as_str(), &real["item"], &real["preview"]),
            ("item", &json!("Rare Candy"), &json!(false))
        );
        assert_eq!(end["connected"], json!(true));

        // Turning the overlay off and on mid-Preview ends it: new pages see the real room.
        app.overlay_preview().await.unwrap();
        app.overlay_set(false, 0).await;
        let port = app.overlay_set(true, 0).await.port;
        assert!(!app.overlay().await.previewing);
        let mut feed = Feed::open(port).await;
        let (_, first) = feed.next().await;
        assert_eq!(
            (&first["preview"], &first["connected"]),
            (&json!(false), &json!(true))
        );
        // A new Preview plays alone: the cut one sends nothing more.
        app.overlay_preview().await.unwrap();
        assert_eq!(feed.next().await.1["preview"], json!(true));
        let (seen, end) = until_snapshot(&mut feed).await;
        assert_eq!(seen.len(), 8, "{seen:?}");
        assert_eq!(end["preview"], json!(false));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Keeps every event the app emits, in order.
    #[derive(Default)]
    struct Recorder(Mutex<Vec<Event>>);

    impl EventSink for Recorder {
        fn emit(&self, event: Event) {
            lock(&self.0).push(event);
        }
    }

    impl Recorder {
        fn new() -> Arc<Recorder> {
            Arc::new(Recorder::default())
        }

        fn sessions(&self) -> Vec<SessionView> {
            lock(&self.0)
                .iter()
                .filter_map(|e| match e {
                    Event::Session(v) => Some(v.clone()),
                    _ => None,
                })
                .collect()
        }

        fn last_play(&self) -> Option<PlayView> {
            lock(&self.0).iter().rev().find_map(|e| match e {
                Event::Play(v) => Some(v.clone()),
                _ => None,
            })
        }

        fn last_library(&self) -> Option<api::LibraryView> {
            lock(&self.0).iter().rev().find_map(|e| match e {
                Event::Library(v) => Some(v.clone()),
                _ => None,
            })
        }

        fn hosts(&self) -> Vec<HostView> {
            lock(&self.0)
                .iter()
                .filter_map(|e| match e {
                    Event::Host(v) => Some(v.clone()),
                    _ => None,
                })
                .collect()
        }
    }

    /// The fakes one test wires into `Deps`.
    struct Parts {
        fetch: Arc<FakeFetch>,
        connector: Arc<FakeConnector>,
        launcher: Arc<FakeLauncher>,
        catalog: Option<CatalogRun>,
        present: Vec<PathBuf>,
        /// Files that appear on the fake disk after the app is built, such as a RetroArch install.
        late: Arc<Mutex<Vec<PathBuf>>>,
        home: PathBuf,
        quits: Arc<Mutex<usize>>,
        // recipes:
        recipe_runner: Arc<dyn crate::recipe_setup::Runner>,
        recipe_spawn: crate::recipe_setup::Spawn,
        recipes: Vec<String>,
        // twitch:
        twitch: Arc<FakeTwitch>,
        keychain: Arc<FakeKeychain>,
        twitch_connector: Arc<FakeConnector>,
        // rom-onboarding:
        retroarch_build: Option<crate::retroarch_install::RetroArchBuild>,
        // snes-sni:
        sni_build: Option<crate::sni::SniBuild>,
    }

    impl Parts {
        fn new(home: &Path) -> Parts {
            Parts {
                fetch: FakeFetch::new(),
                connector: FakeConnector::new(Vec::new(), &[]),
                launcher: scripted_launcher(),
                catalog: None,
                present: Vec::new(),
                late: Arc::new(Mutex::new(Vec::new())),
                home: home.to_path_buf(),
                quits: Arc::new(Mutex::new(0)),
                recipe_runner: Arc::new(crate::recipe_setup::ProcessRunner),
                recipe_spawn: Arc::new(|_: &crate::recipe_setup::LaunchSpec| {
                    Err(std::io::Error::other("no games in tests"))
                }),
                recipes: Vec::new(),
                // twitch:
                twitch: FakeTwitch::new(),
                keychain: FakeKeychain::new(),
                twitch_connector: FakeConnector::new(Vec::new(), &[]),
                // rom-onboarding:
                retroarch_build: None,
                // snes-sni:
                sni_build: None,
            }
        }

        fn deps(&self) -> Deps {
            let present = self.present.clone();
            let late = self.late.clone();
            let quits = self.quits.clone();
            Deps {
                os: Os::Linux,
                connector: self.connector.clone(),
                fetch: self.fetch.clone(),
                launcher: self.launcher.clone(),
                catalog_run: self.catalog.clone(),
                retroarch: RetroArchPaths {
                    os: Os::Linux,
                    home: self.home.clone(),
                    env: BTreeMap::new(),
                    // rom-onboarding: no pallago RetroArch folder here, so is_own is false for every path.
                    own_dir: None,
                    file_exists: Arc::new(move |path: &Path| {
                        present.iter().any(|p| p == path) || lock(&late).iter().any(|p| p == path)
                    }),
                },
                quit_retroarch: Arc::new(move || *lock_count(&quits) += 1),
                reply_deadline: Duration::from_secs(30),
                host_start_deadline: Duration::from_secs(120),
                link_timeout: Duration::from_secs(5),
                join_timeout: Duration::from_secs(2),
                art_fetch: self.fetch.clone(),
                community_fetch: self.fetch.clone(),
                recipe_fetch: self.fetch.clone(),
                recipe_runner: self.recipe_runner.clone(),
                recipe_spawn: self.recipe_spawn.clone(),
                recipes: self.recipes.clone(),
                // twitch:
                twitch_http: self.twitch.clone(),
                keychain: self.keychain.clone(),
                twitch_connector: self.twitch_connector.clone(),
                twitch_client_id: "test-client".to_string(),
                eventsub_url: "wss://eventsub.test/ws".to_string(),
                // rom-onboarding:
                retroarch_build: self.retroarch_build.clone(),
                // snes-sni:
                sni_build: self.sni_build.clone(),
                // pc-installed: Steam under the temp home.
                steam_scan: None,
            }
        }
    }

    fn lock_count(m: &Mutex<usize>) -> MutexGuard<'_, usize> {
        lock(m)
    }

    fn new_app(
        dir: &Path,
        helper: Option<HelperConfig>,
        sink: &Arc<Recorder>,
        parts: &Parts,
    ) -> App {
        App::with_deps(
            AppOptions {
                data_dir: dir.to_path_buf(),
                helper,
                sink: sink.clone(),
            },
            parts.deps(),
        )
    }

    /// A helper folder with empty scripts, and the config that points at it.
    fn make_helper(dir: &Path) -> HelperConfig {
        let folder = dir.join("helper");
        fs::create_dir_all(&folder).unwrap();
        for script in ["availability_helper.py", "host.py", "play.py", "catalog.py"] {
            fs::write(folder.join(script), "").unwrap();
        }
        HelperConfig {
            executable: PathBuf::from("/py"),
            arguments: vec![
                folder
                    .join("availability_helper.py")
                    .to_string_lossy()
                    .into(),
            ],
            working_directory: dir.join("Archipelago"),
            environment: BTreeMap::new(),
        }
    }

    /// Answers play.py, host.py and the bridge the way the real scripts would. Anything else
    /// (RetroArch, the availability helper) starts and stays open.
    fn scripted_launcher() -> Arc<FakeLauncher> {
        let launcher = FakeLauncher::new();
        launcher.script(|config| {
            let script = Path::new(config.arguments.first()?)
                .file_name()?
                .to_string_lossy()
                .into_owned();
            let arg = |i: usize| config.arguments.get(i).map(String::as_str).unwrap_or("");
            match script.as_str() {
                "play.py" => match arg(1) {
                    "info" => {
                        let path = arg(2);
                        if path.contains("broken") {
                            return Some(vec![json!({"ok": false, "error": "That file isn't a patch."}).to_string()]);
                        }
                        let server = if path.contains("linked") { ADDRESS } else { "" };
                        let base = if path.contains("library") { LIBRARY_ROM } else { "" };
                        // rom-onboarding: a two-checksum patch reports both, with the first as base_checksum.
                        let (base, checksums) = if path.contains("twohash") {
                            (TWOHASH_FIRST, json!([TWOHASH_FIRST, TWOHASH_SECOND]))
                        } else {
                            (base, json!([base]))
                        };
                        // snes-sni: a .apsm patch is a Super Metroid patch, the rest Pokemon Emerald.
                        // finished-rom: a .nes file is a Final Fantasy ROM (for "Ash" when its path
                        // says so), and a .apmq patch is Mystic Quest.
                        let (game, ending, player) = if path.ends_with(".apsm") {
                            ("Super Metroid", ".sfc", "Bridge")
                        } else if path.ends_with(".nes") {
                            let player = if path.contains("ash") { "Ash" } else { "Bridge" };
                            ("Final Fantasy", ".nes", player)
                        } else if path.ends_with(".apmq") {
                            ("Final Fantasy Mystic Quest", ".sfc", "Bridge")
                        } else {
                            ("Pokemon Emerald", ".gba", "Bridge")
                        };
                        Some(vec![json!({
                            "game": game, "player_name": player, "server": server,
                            "base_checksum": base, "base_checksums": checksums, "result_file_ending": ending,
                        })
                        .to_string()])
                    }
                    "patch" => Some(vec![json!({"ok": true}).to_string()]),
                    // smz3: builds the base ROM from its parts: here the bytes "smz3 base".
                    "base" => {
                        let output = Path::new(config.arguments.last()?);
                        fs::create_dir_all(output.parent()?).ok()?;
                        fs::write(output, "smz3 base").ok()?;
                        Some(vec![json!({"ok": true}).to_string()])
                    }
                    // snes-sni: a good SNES ROM is good too.
                    "rom" if arg(3).ends_with("good.gba") || arg(3).ends_with("good.sfc") || arg(3).ends_with("good.nes") => Some(vec![json!({"ok": true}).to_string()]),
                    "rom" => Some(vec![json!({"ok": false, "error": "That isn't the right ROM for this patch."}).to_string()]),
                    // finished-rom: the website's two files, in the order they were given.
                    "site-files" if [arg(3), arg(4)].iter().any(|p| Path::new(p).file_name().is_some_and(|f| f.to_string_lossy().contains("bad"))) => {
                        Some(vec![json!({"error": "That isn't a settings file from finalfantasyrandomizer.com."}).to_string()])
                    }
                    "site-files" => Some(vec![json!({"ok": true, "name": "Bridge", "rom": arg(3), "settings": arg(4)}).to_string()]),
                    // The game client prints the line that means it linked to the room.
                    "client" => Some(vec!["Running handler for Pokemon Emerald".to_string()]),
                    // snes-sni: the SNI client prints the same line once it has linked.
                    "sni-client" => Some(vec!["Running handler for Super Metroid".to_string()]),
                    _ => None,
                },
                "host.py" => match arg(1) {
                    "inspect" => {
                        let players: Vec<Value> = config.arguments[2..]
                            .iter()
                            .map(|file| json!({"file": file, "name": "Bridge", "game": "Pokemon Emerald"}))
                            .collect();
                        Some(vec![json!({"event": "players", "players": players, "problems": []}).to_string()])
                    }
                    "generate" => Some(vec![json!({
                        "event": "generated",
                        "path": Path::new(arg(3)).join("game.archipelago").to_string_lossy(),
                    })
                    .to_string()]),
                    "upload" => Some(vec![json!({
                        "event": "room", "url": "https://archipelago.gg/room/xyz", "address": ADDRESS,
                    })
                    .to_string()]),
                    _ => None,
                },
                _ => None,
            }
        });
        launcher
    }

    fn catalog_run() -> CatalogRun {
        Arc::new(
            |arguments: Vec<String>,
             _input: Option<Vec<u8>>|
             -> BoxFuture<'static, Result<Vec<u8>, CatalogError>> {
                let reply = match arguments.first().map(String::as_str) {
                    Some("roms") => json!({"version": "0.6.3", "games": [
                        {"game": "Pokemon Emerald", "hashes": [LIBRARY_ROM],
                         "patch_file_endings": [".apemerald"], "rom_file_ending": ".gba"},
                        {"game": "Mystery", "hashes": [], "patch_file_endings": [".apmystery"], "rom_file_ending": ".sfc"},
                    ]}),
                    Some("games") => {
                        json!({"version": "0.6.3", "games": ["Pokemon Emerald", "Other"]})
                    }
                    Some("options") => json!({
                        "game": "Pokemon Emerald",
                        "groups": [
                            {"name": "Game Options", "collapsed": false, "options": [
                                {"key": "goal", "name": "Goal", "description": "", "type": "choice", "default": 0,
                                 "choices": [{"value": 0, "label": "Win"}, {"value": 1, "label": "Beat the Elite"}]},
                                {"key": "progression_balancing", "name": "Balancing", "description": "", "type": "range",
                                 "default": 50, "min": 0, "max": 99}
                            ]},
                            {"name": "Advanced", "collapsed": true, "options": [
                                {"key": "accessibility", "name": "Accessibility", "description": "", "type": "toggle", "default": false}
                            ]}
                        ]
                    }),
                    Some("write") => json!({"yaml": "name: Bridge\ngame: Pokemon Emerald\n"}),
                    _ => json!({"error": "unknown command"}),
                };
                Box::pin(async move { Ok(reply.to_string().into_bytes()) })
            },
        )
    }

    /// Holds the first fetch until the test releases it, then answers from the inner fake.
    struct GatedFetch {
        inner: Arc<FakeFetch>,
        gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    }

    impl Fetch for GatedFetch {
        fn get(&self, url: String) -> BoxFuture<'_, Result<(u16, Vec<u8>), FetchError>> {
            let gate = lock(&self.gate).take();
            Box::pin(async move {
                if let Some(gate) = gate {
                    let _ = gate.await;
                }
                self.inner.get(url).await
            })
        }
    }

    /// A zip holding one file, as RetroArch's buildbot serves a core.
    fn zip_with(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(bytes).unwrap();
        writer.finish().unwrap().into_inner()
    }

    /// Polls the session (on tokio's paused clock, so each poll lets the tasks run).
    async fn wait_for_session(app: &App, done: impl Fn(&SessionView) -> bool) {
        for _ in 0..2000 {
            if done(&app.session().await) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the session never reached the expected state");
    }

    async fn wait_for_host(app: &App, done: impl Fn(&HostView) -> bool) {
        for _ in 0..2000 {
            if done(&app.host().await) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the host never reached the expected state");
    }

    async fn wait_for_play(sink: &Recorder, done: impl Fn(&PlayView) -> bool) {
        for _ in 0..2000 {
            if sink.last_play().is_some_and(|v| done(&v)) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the play screen never reached the expected state");
    }

    fn row(view: &PlayView, row: ChecklistRow) -> ChecklistItem {
        view.checklist
            .iter()
            .find(|item| item.row == row)
            .cloned()
            .expect("row is listed")
    }

    // ---------- Join and session ----------

    #[tokio::test(start_paused = true)]
    async fn join_through_a_link_connects_and_remembers_the_room() {
        let dir = temp_dir("join-link");
        let mut parts = Parts::new(&dir);
        parts.fetch.answer(ROOM_PAGE, 200, "");
        parts.fetch.answer(ROOM_STATUS, 200, ROOM_STATUS_BODY);
        let transport = FakeTransport::new(&HANDSHAKE, false);
        let connector = FakeConnector::new(vec![transport], &[]);
        parts.connector = connector.clone();
        let sink = Recorder::new();
        let helper = make_helper(&dir);
        let app = new_app(&dir, Some(helper.clone()), &sink, &parts);

        app.join(ROOM_PAGE.into(), " Bridge ".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;

        let session = app.session().await;
        assert_eq!(session.game, "Pokemon Emerald");
        assert_eq!(session.slot_name, "Bridge");
        assert_eq!(session.room, ADDRESS);
        assert!(
            sink.sessions()
                .iter()
                .any(|s| s.status == Status::Connecting)
        );
        assert_eq!(connector.urls(), vec!["wss://archipelago.gg:38281"]);
        let remembered = vec![RecentRoom {
            target: ROOM_PAGE.into(),
            name: "Bridge".into(),
            game: "Pokemon Emerald".into(),
        }];
        assert_eq!(app.recent_rooms().await, remembered);

        // Settings survive a restart: a new App on the same folder remembers the room.
        let again = App::with_deps(
            AppOptions {
                data_dir: dir.clone(),
                helper: Some(helper),
                sink: Recorder::new(),
            },
            parts.deps(),
        );
        assert_eq!(again.recent_rooms().await, remembered);
        app.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn refused_join_shows_the_refusal_and_is_not_remembered() {
        let dir = temp_dir("join-refused");
        let mut parts = Parts::new(&dir);
        parts.connector = FakeConnector::new(
            vec![FakeTransport::new(
                &[ROOM_INFO, DATA_PACKAGE, REFUSED],
                false,
            )],
            &[],
        );
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.join(ADDRESS.into(), "Nobody".into(), None).await;
        wait_for_session(&app, |s| matches!(s.status, Status::Refused { .. })).await;

        assert_eq!(
            app.session().await.status,
            Status::Refused {
                message: "No player with that name is in this room.".into()
            }
        );
        assert!(app.recent_rooms().await.is_empty());
        app.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn refused_join_is_forgotten_before_a_later_connect() {
        let dir = temp_dir("join-refused-forgotten");
        let mut parts = Parts::new(&dir);
        parts.connector = FakeConnector::new(
            vec![
                FakeTransport::new(&[ROOM_INFO, DATA_PACKAGE, REFUSED], false),
                FakeTransport::new(&HANDSHAKE, false),
            ],
            &[],
        );
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.join(ADDRESS.into(), "Nobody".into(), None).await;
        wait_for_session(&app, |s| matches!(s.status, Status::Refused { .. })).await;
        assert!(lock(&app.inner.pending).is_none());

        // Play's join connects the same way, and must not save the refused room.
        let client = app.inner.client.clone();
        tokio::spawn(async move { client.connect(ADDRESS, "Bridge", None).await });
        wait_for_session(&app, |s| s.status == Status::Connected).await;
        assert!(app.recent_rooms().await.is_empty());
        app.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn link_to_a_missing_room_is_refused_before_connecting() {
        let dir = temp_dir("join-missing");
        let parts = Parts::new(&dir);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.join(ROOM_PAGE.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| matches!(s.status, Status::Refused { .. })).await;

        assert_eq!(
            app.session().await.status,
            Status::Refused {
                message: room_link::JoinError::NotFound.message().into()
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn look_up_room_reads_links_addresses_and_rejects_nonsense() {
        let dir = temp_dir("look-up");
        let parts = Parts::new(&dir);
        parts.fetch.answer(ROOM_PAGE, 200, "");
        parts.fetch.answer(ROOM_STATUS, 200, ROOM_STATUS_BODY);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        let link = app.look_up_room(ROOM_PAGE.into()).await.unwrap();
        assert_eq!(link.target, ROOM_PAGE);
        assert_eq!(link.address, ADDRESS);
        assert_eq!(
            link.players,
            Some(vec![RoomPlayer {
                name: "Bridge".into(),
                game: "Pokemon Emerald".into()
            }])
        );

        let address = app.look_up_room(format!("  {ADDRESS} ")).await.unwrap();
        assert_eq!(
            address,
            RoomLookup {
                target: ADDRESS.into(),
                address: ADDRESS.into(),
                players: None,
            }
        );

        assert_eq!(
            app.look_up_room("   ".into()).await,
            Err(LOOK_UP_MESSAGE.to_string())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn tracker_filter_changes_the_regions_on_screen() {
        let dir = temp_dir("filter");
        let mut parts = Parts::new(&dir);
        parts.connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);
        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;

        let ids = |s: &SessionView| -> Vec<i64> {
            let mut ids: Vec<i64> = s
                .regions
                .iter()
                .flat_map(|r| r.checks.iter().map(|c| c.id))
                .collect();
            ids.sort();
            ids
        };
        // The helper hasn't said anything, so the default is "left".
        let session = app.session().await;
        assert_eq!(session.filter, TrackerFilter::Left);
        assert_eq!(ids(&session), vec![11, 12]);

        app.set_tracker_filter(TrackerFilter::Done).await;
        assert_eq!(ids(&app.session().await), vec![10]);
        app.set_tracker_filter(TrackerFilter::All).await;
        assert_eq!(ids(&app.session().await), vec![10, 11, 12]);
        app.set_tracker_filter(TrackerFilter::Available).await;
        assert!(ids(&app.session().await).is_empty());

        let last = sink.sessions().pop().unwrap();
        assert_eq!(last.filter, TrackerFilter::Available);
        app.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_and_shutdown_end_the_session() {
        let dir = temp_dir("disconnect");
        let mut parts = Parts::new(&dir);
        parts.connector = FakeConnector::new(
            vec![
                FakeTransport::new(&HANDSHAKE, false),
                FakeTransport::new(&HANDSHAKE, false),
            ],
            &[],
        );
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;
        app.disconnect().await;
        assert_eq!(app.session().await.status, Status::Idle);

        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;
        app.shutdown();
        assert_eq!(app.session().await.status, Status::Idle);
    }

    // chat:
    #[tokio::test(start_paused = true)]
    async fn say_trims_and_sends_and_refuses_empty_or_offline() {
        let dir = temp_dir("say");
        let mut parts = Parts::new(&dir);
        let transport = FakeTransport::new(&HANDSHAKE, false);
        parts.connector = FakeConnector::new(vec![transport.clone()], &[]);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        assert_eq!(
            app.say("hi".into()).await,
            Err("You're not connected to the room.".to_string())
        );
        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;
        assert_eq!(
            app.say("   ".into()).await,
            Err("Type a message first.".to_string())
        );
        app.say("  hello  ".into()).await.unwrap();
        assert_eq!(
            transport.sent().last().unwrap(),
            r#"[{"cmd":"Say","text":"hello"}]"#
        );
        app.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_while_resolving_link_cancels_the_join() {
        let dir = temp_dir("join-cancel");
        let mut parts = Parts::new(&dir);
        parts.fetch.answer(ROOM_PAGE, 200, "");
        parts.fetch.answer(ROOM_STATUS, 200, ROOM_STATUS_BODY);
        let connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
        parts.connector = connector.clone();
        let (release, gate) = tokio::sync::oneshot::channel();
        let mut deps = parts.deps();
        deps.fetch = Arc::new(GatedFetch {
            inner: parts.fetch.clone(),
            gate: Mutex::new(Some(gate)),
        });
        let sink = Recorder::new();
        let app = App::with_deps(
            AppOptions {
                data_dir: dir.clone(),
                helper: Some(make_helper(&dir)),
                sink: sink.clone(),
            },
            deps,
        );

        app.join(ROOM_PAGE.into(), "Bridge".into(), None).await;
        // Let the join reach the room page and wait there.
        tokio::time::sleep(Duration::from_millis(10)).await;
        app.disconnect().await;
        release.send(()).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;

        assert!(
            connector.urls().is_empty(),
            "a cancelled join must not connect"
        );
        assert!(lock(&app.inner.pending).is_none());
        assert_eq!(app.session().await.status, Status::Idle);
        app.shutdown();
    }

    // ---------- Player file ----------

    #[tokio::test(start_paused = true)]
    async fn player_names_and_file_names_follow_the_archipelago_rules() {
        let dir = temp_dir("names");
        let parts = Parts::new(&dir);
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &parts);

        assert_eq!(
            app.player_name_problem(String::new()).await.as_deref(),
            Some("Choose a player name.")
        );
        assert_eq!(app.player_name_problem("Bridge".into()).await, None);
        assert_eq!(
            app.player_file_name("Pokemon Emerald".into(), "Bridge".into())
                .await,
            "Bridge - Pokemon Emerald.yaml"
        );
        assert_eq!(app.player_file_draft("Pokemon Emerald".into()).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn catalog_lists_games_and_splits_the_options() {
        let dir = temp_dir("catalog");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(catalog_run());
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        assert_eq!(
            app.catalog_games().await,
            Ok(vec!["Pokemon Emerald".to_string(), "Other".to_string()])
        );
        let layout = app.game_options("Pokemon Emerald".into()).await.unwrap();
        assert_eq!(layout.game, "Pokemon Emerald");
        let common: Vec<&str> = layout.common.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(common, vec!["goal"]);
        let more: Vec<&str> = layout.more.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(more, vec!["Game Options", "Advanced"]);
        assert_eq!(layout.more[0].options[0].key, "progression_balancing");
    }

    #[tokio::test(start_paused = true)]
    async fn save_player_file_writes_the_yaml_and_remembers_the_draft() {
        let dir = temp_dir("save");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(catalog_run());
        let sink = Recorder::new();
        let app_one = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        let out = dir.join("Bridge - Pokemon Emerald.yaml");
        let values = json!({"goal": 1, "progression_balancing": 50, "accessibility": false});
        app_one
            .save_player_file(
                "Pokemon Emerald".into(),
                "Bridge".into(),
                values.as_object().unwrap().clone(),
                out.to_string_lossy().into_owned(),
            )
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(&out).unwrap(),
            "name: Bridge\ngame: Pokemon Emerald\n"
        );

        let draft = PlayerFileDraft {
            name: "Bridge".into(),
            changes: json!({"goal": 1}).as_object().unwrap().clone(),
            saved_to: Some(out.to_string_lossy().into_owned()),
        };
        assert_eq!(
            app_one.player_file_draft("Pokemon Emerald".into()).await,
            Some(draft.clone())
        );

        // The former Swift draftsAreRememberedPerGame: a new run of the app still has it.
        let app_two = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);
        assert_eq!(
            app_two.player_file_draft("Pokemon Emerald".into()).await,
            Some(draft)
        );
        assert_eq!(app_two.player_file_draft("Other".into()).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn player_file_yaml_returns_the_yaml_without_saving() {
        let dir = temp_dir("player-yaml");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(catalog_run());
        let app = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);

        let values = json!({"goal": 1, "progression_balancing": 50, "accessibility": false});
        let yaml = app
            .player_file_yaml(
                "Pokemon Emerald".into(),
                "Bridge".into(),
                values.as_object().unwrap().clone(),
            )
            .await
            .unwrap();
        assert_eq!(yaml, "name: Bridge\ngame: Pokemon Emerald\n");
        assert!(!dir.join("Bridge - Pokemon Emerald.yaml").exists());
        assert_eq!(app.player_file_draft("Pokemon Emerald".into()).await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn without_the_helper_the_catalog_and_patch_files_say_so() {
        let dir = temp_dir("no-helper");
        let parts = Parts::new(&dir);
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &parts);

        assert_eq!(
            app.catalog_games().await,
            Err(NO_HELPER_CATALOG.to_string())
        );
        assert_eq!(
            app.game_options("Pokemon Emerald".into()).await,
            Err(NO_HELPER_CATALOG.to_string())
        );
        assert_eq!(
            app.save_player_file(
                "Pokemon Emerald".into(),
                "Bridge".into(),
                Map::new(),
                "/x.yaml".into()
            )
            .await,
            Err(NO_HELPER_CATALOG.to_string())
        );
        assert_eq!(
            app.play_open("/patches/open.apemerald".into()).await,
            Err(NO_HELPER_PATCH.to_string())
        );
    }

    // ---------- Host ----------

    #[tokio::test(start_paused = true)]
    async fn host_collects_players_creates_a_website_game_and_resets() {
        let dir = temp_dir("host");
        let parts = Parts::new(&dir);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        assert_eq!(app.host().await.phase, HostPhase::Collecting);
        app.host_add(vec!["/players/a.apemerald".into()]).await;
        let view = app.host().await;
        assert_eq!(view.players.len(), 1);
        assert_eq!(view.players[0].name, "Bridge");
        assert_eq!(view.players[0].id, "/players/a.apemerald\nBridge");

        app.host_remove(view.players[0].id.clone()).await;
        assert!(app.host().await.players.is_empty());

        app.host_add(vec!["/players/a.apemerald".into()]).await;
        app.host_create(HostRoute::Website).await;
        wait_for_host(&app, |v| matches!(v.phase, HostPhase::Hosted { .. })).await;
        match app.host().await.phase {
            HostPhase::Hosted { game } => {
                assert_eq!(game.link, "https://archipelago.gg/room/xyz");
                assert_eq!(game.join_address, ADDRESS);
                assert!(!game.on_this_computer);
                assert_eq!(game.password, None);
            }
            other => panic!("expected Hosted, got {other:?}"),
        }

        app.host_stop().await;
        assert_eq!(app.host().await.phase, HostPhase::Collecting);
        app.host_reset().await;
        let reset = app.host().await;
        assert!(reset.players.is_empty());
        assert_eq!(reset.phase, HostPhase::Collecting);
        assert!(sink.hosts().len() >= 4, "every host change is emitted");
    }

    // ---------- Play ----------

    #[tokio::test(start_paused = true)]
    async fn patch_files_are_recognised_by_their_extension() {
        let dir = temp_dir("patch-ext");
        let parts = Parts::new(&dir);
        let app = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);
        assert!(app.is_patch_file("/p/a.apemerald".into()).await);
        assert!(!app.is_patch_file("/p/a.apworld".into()).await);
        assert!(!app.is_patch_file("/p/a.app".into()).await);
        assert!(!app.is_patch_file("/p/notes.txt".into()).await);
    }

    #[tokio::test(start_paused = true)]
    async fn play_opens_a_patch_and_fills_in_the_checklist() {
        let dir = temp_dir("play-open");
        let mut parts = Parts::new(&dir);
        parts.present = vec![PathBuf::from(RETROARCH)];
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        let view = app
            .play_open("/patches/open.apemerald".into())
            .await
            .unwrap();
        assert_eq!(view.patch.game, "Pokemon Emerald");
        assert_eq!(view.patch.server, "");
        assert!(!view.can_play);
        assert!(!row(&view, ChecklistRow::RoomAddress).done);
        assert!(!row(&view, ChecklistRow::RetroArch).done);
        assert!(!row(&view, ChecklistRow::Core).done);

        app.play_set_room_address(ADDRESS.into()).await;
        assert!(row(&sink.last_play().unwrap(), ChecklistRow::RoomAddress).done);

        app.play_choose_retroarch(RETROARCH.into()).await;
        let view = sink.last_play().unwrap();
        assert!(row(&view, ChecklistRow::RetroArch).done);
        assert!(
            !row(&view, ChecklistRow::Core).done,
            "the core isn't on disk"
        );
        assert_eq!(
            app.play_open("/patches/broken.apemerald".into()).await,
            Err("That file isn't a patch.".to_string())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn choosing_a_rom_checks_it_and_remembers_the_right_one() {
        let dir = temp_dir("rom");
        let parts = Parts::new(&dir);
        let good = dir.join("emerald.good.gba");
        let wrong = dir.join("wrong.gba");
        fs::write(&good, "rom").unwrap();
        fs::write(&wrong, "rom").unwrap();
        let sink = Recorder::new();
        let app_one = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app_one
            .play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app_one
            .play_choose_rom(wrong.to_string_lossy().into_owned())
            .await;
        let view = sink.last_play().unwrap();
        let rom = row(&view, ChecklistRow::Rom);
        assert!(!rom.done);
        assert_eq!(rom.detail, "That isn't the right ROM for this patch.");

        app_one
            .play_choose_rom(good.to_string_lossy().into_owned())
            .await;
        let rom = row(&sink.last_play().unwrap(), ChecklistRow::Rom);
        assert!(rom.done);
        assert_eq!(rom.detail, "emerald.good.gba");

        // The next launch finds the remembered ROM and checks it again.
        let relaunched = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);
        assert!(
            row(
                &relaunched
                    .play_open("/patches/linked.apemerald".into())
                    .await
                    .unwrap(),
                ChecklistRow::Rom
            )
            .done
        );
    }

    #[tokio::test(start_paused = true)]
    async fn rom_check_result_is_dropped_when_another_patch_is_open() {
        let dir = temp_dir("rom-swap");
        let parts = Parts::new(&dir);
        let rom = dir.join("emerald.good.gba");
        fs::write(&rom, "rom").unwrap();
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.play_open("/patches/open.apemerald".into())
            .await
            .unwrap();
        // Hold play.py's answer to the ROM check until the test releases it.
        let (checking, lines) = FakeChannel::new();
        parts.launcher.queue((checking.clone(), lines));
        let check = tokio::spawn({
            let app = app.clone();
            let rom = rom.to_string_lossy().into_owned();
            async move { app.play_choose_rom(rom).await }
        });
        for _ in 0..2000 {
            if parts.launcher.launches() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        checking.push(&json!({"ok": true}).to_string());
        checking.finish();
        check.await.unwrap();

        {
            let open = lock(&app.inner.open_patch);
            let open = open.as_ref().unwrap();
            assert_eq!(open.path, PathBuf::from("/patches/linked.apemerald"));
            assert!(!matches!(
                open.setup.rom,
                crate::play_checklist::RomCheck::Ok(_)
            ));
        }
        assert!(lock(&app.inner.settings).roms.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn install_core_downloads_it_from_the_zip_and_reports_failure() {
        let dir = temp_dir("core");
        let home = dir.join("home");
        let mut parts = Parts::new(&home);
        parts.present = vec![PathBuf::from(RETROARCH)];
        let url = platform::core_download_url(Os::Linux, "mgba_libretro.so");
        parts.fetch.answer(
            &url,
            200,
            zip_with("nightly/mgba_libretro.so", b"core bytes"),
        );
        parts.fetch.answer(
            platform::CORE_INFO_URL,
            200,
            zip_with("mgba_libretro.info", b"info text"),
        );
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app.play_choose_retroarch(RETROARCH.into()).await;
        app.play_install_core().await.unwrap();
        let core = home.join(".config/retroarch/cores/mgba_libretro.so");
        assert_eq!(fs::read(&core).unwrap(), b"core bytes");
        let info = home.join(".config/retroarch/cores/mgba_libretro.info");
        assert_eq!(fs::read(&info).unwrap(), b"info text");

        // A download the server refuses gives the sentence the player is shown.
        let mut refused = Parts::new(&home);
        refused.present = vec![PathBuf::from(RETROARCH)];
        refused.fetch.answer(&url, 404, Vec::new());
        let app_refused = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &refused);
        app_refused
            .play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app_refused.play_choose_retroarch(RETROARCH.into()).await;
        assert_eq!(
            app_refused.play_install_core().await,
            Err(CORE_INSTALL_FAILED.to_string())
        );

        // The core downloads but its info file doesn't: the install still counts as failed.
        let mut no_info = Parts::new(&home);
        no_info.present = vec![PathBuf::from(RETROARCH)];
        no_info.fetch.answer(
            &url,
            200,
            zip_with("nightly/mgba_libretro.so", b"core bytes"),
        );
        no_info
            .fetch
            .answer(platform::CORE_INFO_URL, 404, Vec::new());
        let app_no_info = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &no_info);
        app_no_info
            .play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app_no_info.play_choose_retroarch(RETROARCH.into()).await;
        assert_eq!(
            app_no_info.play_install_core().await,
            Err(CORE_INSTALL_FAILED.to_string())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn play_refresh_finds_retroarch_installed_after_opening() {
        let dir = temp_dir("refresh");
        let parts = Parts::new(&dir);
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        assert!(!row(&sink.last_play().unwrap(), ChecklistRow::RetroArch).done);

        // A Flatpak install, which the checklist looks for on Linux.
        lock(&parts.late).push(PathBuf::from(
            "/var/lib/flatpak/exports/bin/org.libretro.RetroArch",
        ));
        app.play_refresh().await;
        assert!(row(&sink.last_play().unwrap(), ChecklistRow::RetroArch).done);
    }

    #[tokio::test(start_paused = true)]
    async fn play_open_retroarch_without_retroarch_says_so() {
        let dir = temp_dir("open-retroarch");
        let parts = Parts::new(&dir);
        let app = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        assert_eq!(
            app.play_open_retroarch().await,
            Err("pallago can't find RetroArch.".to_string())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn play_start_runs_the_steps_through_the_join_and_play_stop_ends_them() {
        let dir = temp_dir("play-start");
        let home = dir.join("home");
        let core = home.join(".config/retroarch/cores/mgba_libretro.so");
        let info = home.join(".config/retroarch/cores/mgba_libretro.info");
        let good = dir.join("emerald.good.gba");
        fs::write(&good, "rom").unwrap();
        let mut parts = Parts::new(&home);
        parts.present = vec![PathBuf::from(RETROARCH), core.clone(), info];
        parts.connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
        let connector = parts.connector.clone();
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app.play_choose_retroarch(RETROARCH.into()).await;
        app.play_choose_rom(good.to_string_lossy().into_owned())
            .await;
        app.play_set_password("hunter2".into()).await;
        app.play_start().await;

        wait_for_play(&sink, |v| {
            v.steps.iter().all(|s| s.state == StepState::Done)
        })
        .await;
        let connect = connector.handed_out()[0].sent_commands();
        assert!(
            connector.handed_out()[0]
                .sent()
                .iter()
                .any(|frame| frame.contains(r#""password":"hunter2""#)),
            "the tracker joins with the password: {connect:?}"
        );
        let view = sink.last_play().unwrap();
        let titles: Vec<&str> = view.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, LaunchStep::ALL.map(LaunchStep::title));
        assert!(
            view.running,
            "RetroArch, the bridge and the game client are still up"
        );
        assert_eq!(connector.urls(), vec!["wss://archipelago.gg:38281"]);
        assert_eq!(app.session().await.status, Status::Connected);

        app.play_stop().await;
        let stopped = sink.last_play().unwrap();
        assert!(!stopped.running);
        assert_eq!(*lock(&parts.quits), 1, "RetroArch was asked to quit");
        assert!(!stopped.retroarch_closed);

        // Reopening the same file (Play comes back after RetroArch closed) keeps the password.
        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        let setup = lock(&app.inner.open_patch).as_ref().unwrap().setup.clone();
        assert_eq!(setup.password, "hunter2");
        app.shutdown();
    }

    // flows:
    #[tokio::test(start_paused = true)]
    async fn play_start_does_not_join_again_when_the_tracker_is_already_in_the_room() {
        let dir = temp_dir("play-start-joined");
        let home = dir.join("home");
        let core = home.join(".config/retroarch/cores/mgba_libretro.so");
        let info = home.join(".config/retroarch/cores/mgba_libretro.info");
        let good = dir.join("emerald.good.gba");
        fs::write(&good, "rom").unwrap();
        let mut parts = Parts::new(&home);
        parts.present = vec![PathBuf::from(RETROARCH), core.clone(), info];
        parts.connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
        let connector = parts.connector.clone();
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;

        app.play_open("/patches/linked.apemerald".into())
            .await
            .unwrap();
        app.play_choose_retroarch(RETROARCH.into()).await;
        app.play_choose_rom(good.to_string_lossy().into_owned())
            .await;
        app.play_set_password("hunter2".into()).await;
        app.play_start().await;

        wait_for_play(&sink, |v| {
            v.steps.iter().all(|s| s.state == StepState::Done)
        })
        .await;
        assert_eq!(connector.urls().len(), 1, "the play start joined again");
        app.shutdown();
    }

    // library:
    // rom-onboarding: a ROM the Library found under the patch's second accepted checksum is still used.
    #[tokio::test(start_paused = true)]
    async fn play_open_finds_a_rom_under_any_accepted_checksum() {
        let dir = temp_dir("twohash-rom");
        let parts = Parts::new(&dir);
        let rom = dir.join("coty.good.gba");
        fs::write(&rom, "rom").unwrap();
        let app = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);
        let path = rom.to_string_lossy().into_owned();
        app.inner.update_settings(|settings| {
            settings
                .roms
                .insert(format!("rom.{TWOHASH_SECOND}"), path.clone());
        });

        let opened = app
            .play_open("/patches/twohash.apemerald".into())
            .await
            .unwrap();
        let row = row(&opened, ChecklistRow::Rom);
        assert!(row.done);
        assert_eq!(row.detail, "coty.good.gba");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn play_open_remembers_the_patch_per_game() {
        let dir = temp_dir("library-patch");
        let parts = Parts::new(&dir);
        let app = new_app(&dir, Some(make_helper(&dir)), &Recorder::new(), &parts);
        app.play_open("/patches/open.apemerald".into())
            .await
            .unwrap();
        assert_eq!(
            lock(&app.inner.settings).recent_patches,
            BTreeMap::from([(
                "Pokemon Emerald".to_string(),
                "/patches/open.apemerald".to_string()
            )])
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn library_finds_a_rom_that_play_then_uses() {
        let dir = temp_dir("library-play");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(catalog_run());
        let roms = dir.join("roms");
        fs::create_dir_all(roms.join("gba")).unwrap();
        let rom = roms.join("gba").join("emerald.good.gba");
        fs::write(&rom, "library rom").unwrap();
        fs::write(roms.join("hack.sfc"), "something else").unwrap();
        let patch = dir.join("library.apemerald");
        fs::write(&patch, "").unwrap();
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.library_add_folder(roms.to_string_lossy().into_owned())
            .await;
        let view = sink.last_library().unwrap();
        assert!(!view.scanning);
        assert_eq!(view.folders, vec![roms.to_string_lossy().into_owned()]);
        let emerald = &view.games[0];
        assert_eq!(
            emerald.rom.as_ref().map(|r| r.path.clone()),
            Some(rom.to_string_lossy().into_owned())
        );
        assert!(emerald.play_ready);
        assert_eq!(emerald.patch, None);
        assert!(!view.games[1].checkable);
        assert_eq!(
            view.unrecognised,
            vec![api::LibraryFile {
                path: roms.join("hack.sfc").to_string_lossy().into_owned(),
                entry: None,
                note: None,
            }]
        );
        assert_eq!(view.unrecognised_count, 1);

        // Play's ROM step fills in from what the Library found.
        let opened = app
            .play_open(patch.to_string_lossy().into_owned())
            .await
            .unwrap();
        let row = row(&opened, ChecklistRow::Rom);
        assert!(row.done);
        assert_eq!(row.detail, "emerald.good.gba");
        assert_eq!(
            app.library().await.games[0].patch.as_deref(),
            Some(&*patch.to_string_lossy())
        );

        // Removing the folder forgets the ROM found in it.
        app.library_remove_folder(roms.to_string_lossy().into_owned())
            .await;
        let view = sink.last_library().unwrap();
        assert!(view.folders.is_empty());
        assert_eq!(view.games[0].rom, None);
        assert!(view.unrecognised.is_empty());
        assert!(rom.exists(), "the Library never touches a ROM");
        fs::remove_dir_all(&dir).unwrap();
    }

    // smz3: both parts found builds SMZ3's ROM, Play uses it, and losing a part drops it.
    #[tokio::test]
    async fn library_builds_smz3_from_both_parts_and_drops_it_with_a_part() {
        let dir = temp_dir("library-smz3");
        let md5 = |b: &[u8]| crate::library::hex(<md5::Md5 as md5::Digest>::new_with_prefix(b));
        let (sm, lttp, combined) = (md5(b"sm rom"), md5(b"lttp rom"), md5(b"smz3 base"));
        let reply = json!({"version": "0.6.3", "games": [{
            "game": "SMZ3", "hashes": [combined], "patch_file_endings": [".apsmz3"], "rom_file_ending": ".sfc",
            "parts": [
                {"label": "Super Metroid (Japan, USA)", "hashes": [sm], "rom_file_ending": ".sfc"},
                {"label": "A Link to the Past (Japan 1.0)", "hashes": [lttp], "rom_file_ending": ".sfc"},
            ],
        }]});
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(Arc::new(move |_: Vec<String>, _: Option<Vec<u8>>| {
            let bytes = reply.to_string().into_bytes();
            Box::pin(async move { Ok(bytes) }) as BoxFuture<'static, Result<Vec<u8>, CatalogError>>
        }));
        let (one, two) = (dir.join("one"), dir.join("two"));
        fs::create_dir_all(&one).unwrap();
        fs::create_dir_all(&two).unwrap();
        fs::write(one.join("Super Metroid.sfc"), "sm rom").unwrap();
        fs::write(two.join("Zelda.sfc"), "lttp rom").unwrap();
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);

        app.library_add_folder(one.to_string_lossy().into_owned())
            .await;
        let game = sink.last_library().unwrap().games.remove(0);
        assert!(!game.play_ready);
        assert_eq!(
            game.parts[0].rom.as_ref().map(|r| r.path.clone()),
            Some(one.join("Super Metroid.sfc").to_string_lossy().into_owned())
        );
        assert_eq!(game.parts[1].rom, None, "the missing part is named");

        app.library_add_folder(two.to_string_lossy().into_owned())
            .await;
        let game = sink.last_library().unwrap().games.remove(0);
        assert!(game.play_ready, "{game:?}");
        let built = dir.join("roms").join(format!("{combined}.sfc"));
        assert_eq!(fs::read(&built).unwrap(), b"smz3 base");
        let base = parts
            .launcher
            .configs()
            .into_iter()
            .find(|c| c.arguments.get(1).map(String::as_str) == Some("base"))
            .expect("play.py base ran");
        assert_eq!(
            &base.arguments[2..],
            [
                "SMZ3".to_string(),
                one.join("Super Metroid.sfc").to_string_lossy().into_owned(),
                two.join("Zelda.sfc").to_string_lossy().into_owned(),
                built.to_string_lossy().into_owned(),
            ]
        );

        app.library_remove_folder(two.to_string_lossy().into_owned())
            .await;
        let game = sink.last_library().unwrap().games.remove(0);
        assert!(!game.play_ready);
        assert!(!built.exists(), "the built ROM goes with its part's folder");
        assert!(one.join("Super Metroid.sfc").exists() && two.join("Zelda.sfc").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    // library-frontend:
    #[tokio::test]
    async fn library_art_for_a_pc_game_asks_for_its_steam_cover() {
        let dir = temp_dir("library-art-steam");
        fs::write(dir.join("library-covers.json"), "{}").unwrap(); // no IGDB cover, whatever is bundled
        let mut parts = Parts::new(&dir);
        parts.recipes = vec![crate::recipe::BUNDLED[0].to_string()];
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &parts);
        assert_eq!(app.library_art("Stardew Valley".into()).await, None);
        assert_eq!(
            parts.fetch.asked(),
            vec![crate::library_art::steam_art_url(413150)]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    // igdb-covers:
    const JPEG: [u8; 5] = [0xFF, 0xD8, 0xFF, 0xE0, 9];

    fn igdb_app(name: &str, list: Option<&str>) -> (PathBuf, Parts, App) {
        let dir = temp_dir(name);
        if let Some(list) = list {
            fs::write(dir.join("library-covers.json"), list).unwrap();
        }
        let mut parts = Parts::new(&dir);
        parts.recipes = vec![crate::recipe::BUNDLED[0].to_string()];
        let app = new_app(&dir, None, &Recorder::new(), &parts);
        (dir, parts, app)
    }

    #[tokio::test]
    async fn library_art_for_a_community_game_comes_from_the_igdb_list() {
        let (dir, parts, app) = igdb_app("library-art-igdb", Some(r#"{"Hades II": "co1abc"}"#));
        let url = crate::library_art::igdb_cover_url("co1abc").unwrap();
        parts.fetch.answer(&url, 200, JPEG.to_vec());
        let cover = app.library_art("Hades II".into()).await.unwrap();
        assert!(cover.image.starts_with("data:image/jpeg;base64,"));
        assert_eq!(cover.source, crate::api::CoverSource::Igdb);
        assert_eq!(parts.fetch.asked(), vec![url]);
        assert_eq!(app.library_art("Not Listed".into()).await, None);
        assert_eq!(
            parts.fetch.asked().len(),
            1,
            "a game the list lacks asks for nothing"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn library_art_tries_the_games_own_source_before_igdb() {
        let list = r#"{"Stardew Valley": "co1sdv"}"#;
        let steam = crate::library_art::steam_art_url(413150);
        let igdb = crate::library_art::igdb_cover_url("co1sdv").unwrap();

        let (dir, parts, app) = igdb_app("library-art-order-steam", Some(list));
        parts.fetch.answer(&steam, 200, JPEG.to_vec());
        parts.fetch.answer(&igdb, 200, JPEG.to_vec());
        let cover = app.library_art("Stardew Valley".into()).await.unwrap();
        assert_eq!(cover.source, crate::api::CoverSource::Steam);
        assert_eq!(
            parts.fetch.asked(),
            vec![steam.clone()],
            "Steam's cover wins"
        );
        fs::remove_dir_all(&dir).unwrap();

        let (dir, parts, app) = igdb_app("library-art-order-igdb", Some(list));
        parts.fetch.answer(&igdb, 200, JPEG.to_vec());
        let cover = app.library_art("Stardew Valley".into()).await.unwrap();
        assert_eq!(cover.source, crate::api::CoverSource::Igdb);
        assert_eq!(
            parts.fetch.asked(),
            vec![steam, igdb],
            "no Steam cover, so IGDB's"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn the_first_cover_starts_a_background_refresh_of_the_list() {
        let (dir, parts, app) = igdb_app("library-art-refresh", None);
        let url = crate::library_art::igdb_cover_url("new123").unwrap();
        parts.fetch.answer(
            crate::library_art::COVERS_URL,
            200,
            br#"{"Zzz Not A Real Game": "new123"}"#.to_vec(),
        );
        parts.fetch.answer(&url, 200, JPEG.to_vec());
        assert_eq!(
            app.library_art("Zzz Not A Real Game".into()).await,
            None,
            "the bundled list has no cover for it"
        );
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert!(
            parts
                .fetch
                .asked()
                .contains(&crate::library_art::COVERS_URL.to_string())
        );
        assert!(
            app.library_art("Zzz Not A Real Game".into())
                .await
                .is_some(),
            "the downloaded list is used"
        );
        let asks = |u: &str| parts.fetch.asked().iter().filter(|a| *a == u).count();
        assert_eq!(asks(crate::library_art::COVERS_URL), 1, "once per run");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn library_without_the_helper_says_so() {
        let dir = temp_dir("library-no-helper");
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &Parts::new(&dir));
        app.library_rescan().await;
        let view = sink.last_library().unwrap();
        assert_eq!(view.error.as_deref(), Some(library::NO_HELPER));
        assert!(view.games.is_empty() && !view.scanning);
        fs::remove_dir_all(&dir).unwrap();
    }

    // pc-installed:
    #[tokio::test]
    async fn library_refresh_finds_pc_games_installed_in_steam() {
        let dir = temp_dir("library-steam");
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &Parts::new(&dir));
        // Joined one part at a time, as the scan does, so the string matches on Windows too.
        let apps = dir.join(".local/share/Steam").join("steamapps");
        fs::create_dir_all(apps.join("common").join("Hollow Knight")).unwrap();
        fs::write(
            apps.join("appmanifest_367520.acf"),
            "\"AppState\"\n{\n\t\"installdir\"\t\t\"Hollow Knight\"\n}\n",
        )
        .unwrap();
        app.inner.steam_rescan().await;
        let folder = apps
            .join("common")
            .join("Hollow Knight")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            app.library().await.steam,
            std::collections::BTreeMap::from([("Hollow Knight".to_string(), folder)])
        );
        // Uninstalled in Steam: the next refresh drops it.
        fs::remove_file(apps.join("appmanifest_367520.acf")).unwrap();
        app.inner.steam_rescan().await;
        assert!(sink.last_library().unwrap().steam.is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn library_shows_the_roms_without_waiting_for_steam() {
        let dir = temp_dir("library-steam-slow");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(catalog_run());
        let sink = Recorder::new();
        // A Steam scan stuck on a slow drive until the test lets it go.
        let (release, stuck) = std::sync::mpsc::channel::<()>();
        let stuck = Mutex::new(stuck);
        let mut deps = parts.deps();
        deps.steam_scan = Some(Arc::new(move || {
            let _ = lock(&stuck).recv();
            std::collections::BTreeMap::from([("Hollow Knight".to_string(), "/s/HK".to_string())])
        }));
        let app = App::with_deps(
            AppOptions {
                data_dir: dir.clone(),
                helper: Some(make_helper(&dir)),
                sink: sink.clone(),
            },
            deps,
        );
        app.library_rescan().await;
        let view = sink.last_library().unwrap();
        assert!(
            !view.scanning && !view.games.is_empty(),
            "the ROM results are out"
        );
        assert!(view.steam.is_empty(), "while Steam is still being read");
        release.send(()).unwrap();
        for _ in 0..1000 {
            if !app.library().await.steam.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(
            sink.last_library().unwrap().steam.len(),
            1,
            "then its own update"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    // community:
    fn community_world(package: &str, version: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(format!("{package}/__init__.py"), options)
            .unwrap();
        zip.start_file(format!("{package}/archipelago.json"), options)
            .unwrap();
        zip.write_all(
            json!({"game": "Tiny", "world_version": version})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
        zip.finish().unwrap().into_inner()
    }

    /// An index with "tiny" at `version`, an 18+ game, an unfinished one and a tool.
    fn community_index(fetch: &FakeFetch, version: &str, bytes: &[u8]) {
        fetch.answer(crate::community::INDEX_URL, 200, index_json(version, bytes));
        fetch.answer(
            &format!("https://github.com/o/tiny/releases/download/v{version}/tiny.apworld"),
            200,
            bytes.to_vec(),
        );
    }

    fn index_json(version: &str, bytes: &[u8]) -> String {
        let entry = |id: &str, version: &str, bytes: &[u8], flags: &[&str]| {
            json!({"world": format!("https://github.com/o/{id}/releases/download/v{version}/{id}.apworld"),
                   "size": bytes.len(), "hash_sha256": crate::community::sha256_hex(bytes),
                   "metadata": {"game": "", "id": id, "world_version": version, "tag_version": version,
                                "created_at": "2026-12-01T00:00:00Z", "flags": flags}})
        };
        let index = json!({"index_version": 1, "worlds": [
            entry("tiny", version, bytes, &[]),
            entry("late", "1.0.0", b"late", &["after_dark"]),
            entry("shy", "1.0.0", b"shy", &["unready"]),
            entry("tracker", "1.0.0", b"tracker", &[]),
        ], "meta": {"tiny": {"game": "Tiny", "description": "A tiny game.", "authors": ["Ann"]},
                    "late": {"game": "Late Night"}, "shy": {"game": "Shy"},
                    "tracker": {"game": "Universal Tracker"}}});
        index.to_string()
    }

    /// A helper whose Archipelago is 0.6.9, with its user folder under `dir/data`.
    fn community_helper(dir: &Path) -> HelperConfig {
        let mut helper = make_helper(dir);
        let ap = dir.join("ap");
        fs::create_dir_all(&ap).unwrap();
        fs::write(ap.join("Utils.py"), "\n__version__ = \"0.6.9\"\n").unwrap();
        let user = dir.join("data").join("Archipelago");
        helper
            .environment
            .insert("PYTHONPATH".into(), ap.to_string_lossy().into());
        helper
            .environment
            .insert("PALLAGO_AP_USER_DIR".into(), user.to_string_lossy().into());
        helper
    }

    /// The listed version of "tiny" once the list is ready and `wanted` holds for it.
    async fn tiny_when(app: &App, wanted: impl Fn(&str, bool) -> bool) -> String {
        for _ in 0..200 {
            if let api::CommunityList::Ready { worlds, stale, .. } = app.community().await.list {
                let tiny = worlds.iter().find(|w| w.id == "tiny").unwrap();
                if wanted(&tiny.version, stale) {
                    return tiny.version.clone();
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the community list never got there");
    }

    #[tokio::test]
    async fn community_list_is_kept_on_disk_and_refreshed_after_a_day() {
        let index = crate::community::INDEX_URL;
        let run = |age_hours: u64, online: bool| {
            let dir = temp_dir("app-community-cache");
            let cache = dir.join("data").join("cache").join("community");
            fs::create_dir_all(&cache).unwrap();
            let file = fs::File::create(cache.join("index.json")).unwrap();
            use std::io::Write as _;
            (&file)
                .write_all(index_json("1.0.0", b"v1").as_bytes())
                .unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age_hours * 3600))
                .unwrap();
            let parts = Parts::new(&dir);
            if online {
                parts.fetch.answer(index, 200, index_json("2.0.0", b"v2"));
            } else {
                parts.fetch.fail(index, FetchError::Offline);
            }
            let app = new_app(
                &dir.join("data"),
                Some(community_helper(&dir)),
                &Recorder::new(),
                &parts,
            );
            (dir, parts, app)
        };
        let asked = |parts: &Parts| parts.fetch.asked().iter().filter(|u| *u == index).count();

        // A copy less than a day old is shown and not downloaded again.
        let (dir, parts, app) = run(2, true);
        assert_eq!(tiny_when(&app, |_, stale| !stale).await, "1.0.0");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(asked(&parts), 0);
        // Retry downloads it anyway, and saves it.
        app.community_retry().await;
        tiny_when(&app, |v, _| v == "2.0.0").await;
        assert_eq!(asked(&parts), 1);
        let saved = fs::read_to_string(dir.join("data/cache/community/index.json")).unwrap();
        assert!(saved.contains("2.0.0"));
        fs::remove_dir_all(&dir).unwrap();

        // An older copy is replaced by a fresh download.
        let (dir, parts, app) = run(30, true);
        assert_eq!(
            tiny_when(&app, |v, stale| v == "2.0.0" && !stale).await,
            "2.0.0"
        );
        assert_eq!(asked(&parts), 1);
        fs::remove_dir_all(&dir).unwrap();

        // When the download fails, the old copy stays, marked as not refreshed.
        let (dir, parts, app) = run(30, false);
        assert_eq!(tiny_when(&app, |_, stale| stale).await, "1.0.0");
        assert_eq!(asked(&parts), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    async fn ready_list(app: &App) -> Vec<api::ListedWorld> {
        for _ in 0..200 {
            if let api::CommunityList::Ready { worlds, .. } = app.community().await.list {
                return worlds;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the community list never loaded");
    }

    #[tokio::test]
    async fn the_runs_order_is_saved_and_read_back_after_a_restart() {
        let dir = temp_dir("app-runs-sort");
        let parts = Parts::new(&dir);
        let data = dir.join("data");
        let app = new_app(&data, None, &Recorder::new(), &parts);
        assert_eq!(app.runs_sort().await, api::RunsSort::Recent);
        app.set_runs_sort(api::RunsSort::Progress).await;
        assert_eq!(app.runs_sort().await, api::RunsSort::Progress);
        let again = new_app(&data, None, &Recorder::new(), &parts);
        assert_eq!(again.runs_sort().await, api::RunsSort::Progress);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn community_tools_are_hidden_until_asked_but_stay_when_installed() {
        let dir = temp_dir("app-community-tools");
        let parts = Parts::new(&dir);
        community_index(&parts.fetch, "1.0.0", &community_world("tiny", "1.0.0"));
        let tracker = community_world("tracker", "1.0.0");
        let index = index_json("1.0.0", b"tiny").replace(
            &crate::community::sha256_hex(b"tracker"),
            &crate::community::sha256_hex(&tracker),
        );
        let mut index: serde_json::Value = serde_json::from_str(&index).unwrap();
        index["worlds"][3]["size"] = json!(tracker.len());
        parts
            .fetch
            .answer(crate::community::INDEX_URL, 200, index.to_string());
        parts.fetch.answer(
            "https://github.com/o/tracker/releases/download/v1.0.0/tracker.apworld",
            200,
            tracker,
        );
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        let ids = |list: Vec<api::ListedWorld>| list.into_iter().map(|w| w.id).collect::<Vec<_>>();

        assert_eq!(ids(ready_list(&app).await), vec!["tiny"]);
        assert!(!app.community().await.show_non_games);
        let view = app.community_show_non_games(true).await;
        assert!(view.show_non_games && !view.show_after_dark);
        assert_eq!(ids(ready_list(&app).await), vec!["tiny", "tracker"]);

        // Installed, it stays among the installed worlds whatever the setting says.
        app.community_install("tracker".into()).await.unwrap();
        let view = app.community_show_non_games(false).await;
        assert_eq!(ids(ready_list(&app).await), vec!["tiny"]);
        let installed: Vec<_> = view
            .installed
            .iter()
            .map(|w| w.list_id.as_deref())
            .collect();
        assert_eq!(installed, vec![Some("tracker")]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn community_installs_updates_and_removes_worlds() {
        let dir = temp_dir("app-community");
        let helper = community_helper(&dir);
        let worlds = dir.join("data").join("Archipelago").join("worlds");
        let mut parts = Parts::new(&dir);
        let runs = Arc::new(Mutex::new(0usize));
        let counted = runs.clone();
        parts.catalog = Some(Arc::new(move |arguments: Vec<String>, _| {
            let reply = match arguments[0].as_str() {
                "games" => {
                    *lock(&counted) += 1;
                    json!({"version": "0.6.9", "games": ["Tiny"], "installed": [
                        {"file": "tiny.apworld", "game": "Tiny", "error": null}]})
                }
                _ => json!({"version": "0.6.9", "games": []}),
            };
            Box::pin(async move { Ok(reply.to_string().into_bytes()) })
        }));
        let v1 = community_world("tiny", "1.0.0");
        community_index(&parts.fetch, "1.0.0", &v1);
        let sink = Recorder::new();
        let app = new_app(&dir.join("data"), Some(helper), &sink, &parts);

        // The list hides 18+ and unfinished games by default.
        let list = ready_list(&app).await;
        let ids: Vec<&str> = list.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, vec!["tiny"]);
        assert_eq!(list[0].repo, "o/tiny");
        app.community_show_after_dark(true).await;
        let list = ready_list(&app).await;
        assert_eq!(
            list.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(),
            vec!["late", "tiny"]
        );

        // Install: the file lands in the worlds folder and its source is remembered.
        let view = app.community_install("tiny".into()).await.unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v1);
        assert_eq!(view.installed.len(), 1);
        let world = &view.installed[0];
        assert_eq!(
            (world.game.as_str(), world.version.as_deref()),
            ("Tiny", Some("1.0.0"))
        );
        assert_eq!(world.repo.as_deref(), Some("o/tiny"));
        assert_eq!(world.update, None);
        let record = lock(&app.inner.settings).installed_worlds["tiny.apworld"].clone();
        assert_eq!(record.sha256, crate::community::sha256_hex(&v1));
        // The game list runs again for the new set of worlds.
        let before = *lock(&runs);
        assert_eq!(app.catalog_games().await, Ok(vec!["Tiny".to_string()]));
        assert_eq!(app.catalog_games().await, Ok(vec!["Tiny".to_string()]));
        assert!(*lock(&runs) <= before + 1);
        // Once Archipelago loaded it, the view names the game it loaded as, which the Library
        // shows as a community game rather than an official one.
        assert_eq!(
            app.community().await.installed[0].name.as_deref(),
            Some("Tiny")
        );

        // A newer version on the list shows as an update; installing it replaces the file.
        let v2 = community_world("tiny", "2.0.0");
        community_index(&parts.fetch, "2.0.0", &v2);
        app.community_retry().await;
        ready_list(&app).await;
        let view = app.community().await;
        assert_eq!(view.installed[0].update.as_deref(), Some("2.0.0"));
        let view = app.community_install("tiny".into()).await.unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v2);
        assert_eq!(view.installed[0].version.as_deref(), Some("2.0.0"));
        assert_eq!(view.installed[0].update, None);

        // Remove deletes the file and forgets it; paths outside the folder are refused.
        let path = view.installed[0].path.clone();
        assert!(
            app.community_remove(dir.join("x.apworld").to_string_lossy().into())
                .await
                .is_err()
        );
        let view = app.community_remove(path).await.unwrap();
        assert!(view.installed.is_empty());
        assert!(!worlds.join("tiny.apworld").exists());
        assert!(lock(&app.inner.settings).installed_worlds.is_empty());

        // From a file: inspected for the confirmation, then installed.
        let file = dir.join("Tiny World.apworld");
        fs::write(&file, &v1).unwrap();
        let pending = app
            .community_inspect_file(file.to_string_lossy().into())
            .await
            .unwrap();
        assert_eq!(pending.game, "Tiny");
        assert_eq!(pending.version.as_deref(), Some("1.0.0"));
        assert_eq!(pending.replaces, None);
        // A file that changed after the confirmation isn't installed.
        assert!(
            app.community_install_file(file.to_string_lossy().into(), "0".repeat(64))
                .await
                .unwrap_err()
                .contains("changed")
        );
        let view = app
            .community_install_file(file.to_string_lossy().into(), pending.sha256.clone())
            .await
            .unwrap();
        assert_eq!(
            view.installed[0].from_file.as_deref(),
            Some("Tiny World.apworld")
        );
        assert!(worlds.join("tiny.apworld").exists());
        let again = app
            .community_inspect_file(file.to_string_lossy().into())
            .await
            .unwrap();
        assert_eq!(again.replaces.as_deref(), Some("1.0.0"));
        fs::write(dir.join("junk.apworld"), b"junk").unwrap();
        assert!(
            app.community_inspect_file(dir.join("junk.apworld").to_string_lossy().into())
                .await
                .is_err()
        );

        // A file copied in by hand that isn't a zip is moved aside before Archipelago runs.
        fs::write(worlds.join("junk.apworld"), b"junk").unwrap();
        app.catalog_games().await.unwrap();
        let disabled = dir
            .join("data")
            .join("worlds-disabled")
            .join("junk.apworld");
        assert_eq!(fs::read(&disabled).unwrap(), b"junk");
        let view = app.community().await;
        let junk = view.installed.iter().find(|w| w.game == "junk").unwrap();
        assert!(junk.error.as_deref().unwrap().contains("moved it to"));
        let view = app.community_remove(junk.path.clone()).await.unwrap();
        assert!(!disabled.exists());
        assert_eq!(view.installed.len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn community_hides_built_in_worlds_and_installs_hyphenated_ones() {
        let dir = temp_dir("app-community-builtin");
        let worlds = dir.join("data").join("Archipelago").join("worlds");
        let mut parts = Parts::new(&dir);
        parts.catalog = Some(Arc::new(move |arguments: Vec<String>, _| {
            let reply = match arguments[0].as_str() {
                "games" => json!({"version": "0.6.9", "games": ["Tiny", "Pokemon Emerald"],
                    "builtin": ["pokemon_emerald"], "installed": [
                    {"file": "pokemon_emerald.apworld", "game": "Pokemon Emerald",
                     "error": "Archipelago already includes Pokemon Emerald, so this copy isn't used."}]}),
                _ => json!({"version": "0.6.9", "games": []}),
            };
            Box::pin(async move { Ok(reply.to_string().into_bytes()) })
        }));
        let dash = community_world("tiny-dash", "1.0.0");
        let emerald = community_world("pokemon_emerald", "2.6.0");
        let entry = |id: &str, bytes: &[u8]| {
            json!({"world": format!("https://github.com/o/{id}/releases/download/v1/{id}.apworld"),
                   "size": bytes.len(), "hash_sha256": crate::community::sha256_hex(bytes),
                   "metadata": {"game": "", "id": id, "world_version": "1.0.0", "tag_version": "1",
                                "created_at": "2026-12-01T00:00:00Z"}})
        };
        let index = json!({"index_version": 1,
            "worlds": [entry("tiny-dash", &dash), entry("pokemon_emerald", &emerald)], "meta": {}});
        parts
            .fetch
            .answer(crate::community::INDEX_URL, 200, index.to_string());
        parts.fetch.answer(
            "https://github.com/o/tiny-dash/releases/download/v1/tiny-dash.apworld",
            200,
            dash.clone(),
        );
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        app.catalog_games().await.unwrap();

        // Archipelago's own pokemon_emerald would win over the listed file, so it isn't offered.
        let list = ready_list(&app).await;
        let ids: Vec<&str> = list.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, vec!["tiny-dash"]);

        // A hyphenated package installs under its own name.
        app.community_install("tiny-dash".into()).await.unwrap();
        assert_eq!(fs::read(worlds.join("tiny-dash.apworld")).unwrap(), dash);

        // One installed by hand shows why it isn't used, and can be removed.
        fs::write(worlds.join("pokemon_emerald.apworld"), &emerald).unwrap();
        app.catalog_games().await.unwrap();
        let view = app.community().await;
        let copy = view
            .installed
            .iter()
            .find(|w| w.path.ends_with("pokemon_emerald.apworld"))
            .unwrap();
        assert!(copy.error.as_deref().unwrap().contains("already includes"));
        app.community_remove(copy.path.clone()).await.unwrap();
        assert!(!worlds.join("pokemon_emerald.apworld").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn community_falls_back_from_a_changed_file_and_can_install_it_anyway() {
        let dir = temp_dir("app-community-changed");
        let worlds = dir.join("data").join("Archipelago").join("worlds");
        let parts = Parts::new(&dir);
        let (v1, v2) = (
            community_world("tiny", "1.0.0"),
            community_world("tiny", "2.0.0"),
        );
        let url =
            |v: &str| format!("https://github.com/o/tiny/releases/download/v{v}/tiny.apworld");
        let entry = |v: &str, bytes: &[u8]| {
            json!({"world": url(v), "size": bytes.len(), "hash_sha256": crate::community::sha256_hex(bytes),
                   "metadata": {"id": "tiny", "world_version": v, "created_at": "2026-12-01T00:00:00Z"}})
        };
        let index = json!({"worlds": [entry("2.0.0", &v2), entry("1.0.0", &v1)],
                           "meta": {"tiny": {"game": "Tiny"}}});
        parts
            .fetch
            .answer(crate::community::INDEX_URL, 200, index.to_string());
        // The author replaced 2.0.0's file after it was listed.
        let replaced = community_world("tiny", "2.0.1");
        parts.fetch.answer(&url("2.0.0"), 200, replaced.clone());
        parts.fetch.answer(&url("1.0.0"), 200, v1.clone());
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        ready_list(&app).await;

        // The older version that matches is installed, and the player is told.
        let view = app.community_install("tiny".into()).await.unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v1);
        let changed = view.changed.clone().unwrap();
        assert_eq!(
            changed.message,
            "Tiny 2.0.0 was changed after it was listed, so pallago installed 1.0.0 instead."
        );
        assert_eq!(changed.sha256, crate::community::sha256_hex(&replaced));
        assert_eq!(changed.installed.as_deref(), Some("1.0.0"));
        // 2.0.0 isn't offered as an update while the list still records the file it replaced.
        let world = &view.installed[0];
        assert_eq!(
            (world.version.as_deref(), world.update.as_deref()),
            (Some("1.0.0"), None)
        );
        assert!(!world.unchecked);
        app.community_retry().await;
        ready_list(&app).await;
        assert_eq!(app.community().await.installed[0].update, None);

        // Installing it anyway takes only the file the player was warned about: another SHA-256
        // is refused before anything is downloaded, and the offer stays.
        let asked = |parts: &Parts| {
            parts
                .fetch
                .asked()
                .iter()
                .filter(|u| **u == url("2.0.0"))
                .count()
        };
        let before = asked(&parts);
        assert!(
            app.community_install_changed("tiny".into(), "2.0.0".into(), "0".repeat(64))
                .await
                .unwrap_err()
                .contains("Install it again from")
        );
        assert_eq!(asked(&parts), before);
        assert!(app.community().await.changed.is_some());
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v1);
        let view = app
            .community_install_changed("tiny".into(), "2.0.0".into(), changed.sha256.clone())
            .await
            .unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), replaced);
        assert_eq!(view.changed, None);
        let world = &view.installed[0];
        assert_eq!(
            (world.version.as_deref(), world.update.as_deref()),
            (Some("2.0.0"), None)
        );
        assert!(world.unchecked);
        assert!(lock(&app.inner.settings).installed_worlds["tiny.apworld"].unchecked);

        // The offer was used, so it can't be used again.
        assert!(
            app.community_install_changed("tiny".into(), "2.0.0".into(), changed.sha256.clone())
                .await
                .is_err()
        );

        // When no older version matches either, nothing is installed, and the changed file is offered.
        app.community_remove(world.path.clone()).await.unwrap();
        parts
            .fetch
            .answer(&url("1.0.0"), 200, b"also changed".to_vec());
        // Served from here on: a file that isn't the listed world.
        let other = community_world("other", "2.0.0");
        parts.fetch.answer(&url("2.0.0"), 200, other.clone());
        let message = app.community_install("tiny".into()).await.unwrap_err();
        assert!(message.contains("was changed after the community list recorded it"));
        let offer = app.community().await.changed.unwrap();
        assert_eq!(
            (offer.version.as_str(), offer.installed.as_deref()),
            ("2.0.0", None)
        );
        assert_eq!(offer.repo, "o/tiny");
        assert!(!worlds.join("tiny.apworld").exists());

        // A file that isn't the listed world is refused even when confirmed.
        let sha = crate::community::sha256_hex(&other);
        assert!(
            app.community_install_changed("tiny".into(), "2.0.0".into(), sha)
                .await
                .unwrap_err()
                .contains("isn't the game")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Lists "tiny" at each of `versions` (version, the bytes the list records), each served as
    /// recorded.
    fn tiny_versions(parts: &Parts, versions: &[(&str, &[u8])]) {
        let entries: Vec<_> = versions
            .iter()
            .map(|(v, bytes)| {
                json!({"world": tiny_url(v), "size": bytes.len(), "hash_sha256": crate::community::sha256_hex(bytes),
                       "metadata": {"id": "tiny", "world_version": v, "created_at": "2026-12-01T00:00:00Z"}})
            })
            .collect();
        let index = json!({"worlds": entries, "meta": {"tiny": {"game": "Tiny"}}});
        parts
            .fetch
            .answer(crate::community::INDEX_URL, 200, index.to_string());
        for (v, bytes) in versions {
            parts.fetch.answer(&tiny_url(v), 200, bytes.to_vec());
        }
    }

    fn tiny_url(version: &str) -> String {
        format!("https://github.com/o/tiny/releases/download/v{version}/tiny.apworld")
    }

    #[tokio::test]
    async fn community_never_downgrades_when_the_newest_file_changed() {
        let dir = temp_dir("app-community-kept");
        let worlds = dir.join("data").join("Archipelago").join("worlds");
        let parts = Parts::new(&dir);
        let [v1, v2, v3] = ["1.0.0", "2.0.0", "3.0.0"].map(|v| community_world("tiny", v));
        tiny_versions(&parts, &[("2.0.0", &v2), ("1.0.0", &v1)]);
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        ready_list(&app).await;
        app.community_install("tiny".into()).await.unwrap();

        // 3.0.0 is listed, but its file was changed: 2.0.0 is kept, not reinstalled or downgraded.
        tiny_versions(&parts, &[("3.0.0", &v3), ("2.0.0", &v2), ("1.0.0", &v1)]);
        let replaced = community_world("tiny", "3.0.1");
        parts
            .fetch
            .answer(&tiny_url("3.0.0"), 200, replaced.clone());
        app.community_retry().await;
        tiny_when(&app, |v, _| v == "3.0.0").await;
        assert_eq!(
            app.community().await.installed[0].update.as_deref(),
            Some("3.0.0")
        );
        let fetched = |v: &str| {
            parts
                .fetch
                .asked()
                .iter()
                .filter(|u| **u == tiny_url(v))
                .count()
        };
        let (twos, ones) = (fetched("2.0.0"), fetched("1.0.0"));
        let view = app.community_install("tiny".into()).await.unwrap();
        assert_eq!((fetched("2.0.0"), fetched("1.0.0")), (twos, ones));
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v2);
        let changed = view.changed.unwrap();
        assert_eq!(
            changed.message,
            "Tiny 3.0.0 was changed after it was listed, so pallago kept 2.0.0."
        );
        assert_eq!(changed.sha256, crate::community::sha256_hex(&replaced));
        let world = &view.installed[0];
        assert_eq!(
            (world.version.as_deref(), world.update.as_deref()),
            (Some("2.0.0"), None)
        );
        let record = lock(&app.inner.settings).installed_worlds["tiny.apworld"].clone();
        assert_eq!(record.version, "2.0.0");
        assert_eq!(record.sha256, crate::community::sha256_hex(&v2));

        // Removing the world drops the offer for it.
        let view = app.community_remove(world.path.clone()).await.unwrap();
        assert_eq!(view.changed, None);
        fs::remove_dir_all(&dir).unwrap();

        // With 1.0.0 installed, the fallback may still go up to 2.0.0.
        let dir = temp_dir("app-community-up");
        let worlds = dir.join("data").join("Archipelago").join("worlds");
        let parts = Parts::new(&dir);
        tiny_versions(&parts, &[("1.0.0", &v1)]);
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        ready_list(&app).await;
        app.community_install("tiny".into()).await.unwrap();
        tiny_versions(&parts, &[("3.0.0", &v3), ("2.0.0", &v2), ("1.0.0", &v1)]);
        parts
            .fetch
            .answer(&tiny_url("3.0.0"), 200, replaced.clone());
        app.community_retry().await;
        tiny_when(&app, |v, _| v == "3.0.0").await;
        let view = app.community_install("tiny".into()).await.unwrap();
        assert_eq!(fs::read(worlds.join("tiny.apworld")).unwrap(), v2);
        assert_eq!(
            view.changed.unwrap().message,
            "Tiny 3.0.0 was changed after it was listed, so pallago installed 2.0.0 instead."
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn community_installs_a_changed_file_only_from_its_offer() {
        let dir = temp_dir("app-community-offer");
        let parts = Parts::new(&dir);
        let v1 = community_world("tiny", "1.0.0");
        tiny_versions(&parts, &[("1.0.0", &v1)]);
        let app = new_app(
            &dir.join("data"),
            Some(community_helper(&dir)),
            &Recorder::new(),
            &parts,
        );
        ready_list(&app).await;
        // No offer at all: refused, and nothing is downloaded.
        let sha = crate::community::sha256_hex(&v1);
        assert!(
            app.community_install_changed("tiny".into(), "1.0.0".into(), sha)
                .await
                .unwrap_err()
                .contains("Install it again from")
        );
        assert!(!parts.fetch.asked().contains(&tiny_url("1.0.0")));

        // An offer, then the file changes again before it is used: refused, and the offer is gone.
        let changed = community_world("tiny", "1.0.1");
        parts.fetch.answer(&tiny_url("1.0.0"), 200, changed.clone());
        app.community_install("tiny".into()).await.unwrap_err();
        let offer = app.community().await.changed.unwrap();
        parts
            .fetch
            .answer(&tiny_url("1.0.0"), 200, b"again".to_vec());
        assert!(
            app.community_install_changed("tiny".into(), "1.0.0".into(), offer.sha256)
                .await
                .unwrap_err()
                .contains("changed again")
        );
        assert_eq!(app.community().await.changed, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    // recipes:
    // A file of its own, included because a path module here would look under src/app/tests/.
    mod recipes_tests {
        use super::*;
        include!("app_recipes_tests.rs");
    }

    // twitch:
    fn oauth(path: &str) -> String {
        format!("{}/{path}", crate::twitch_auth::OAUTH_BASE)
    }

    fn helix(path: &str) -> String {
        format!("{}/{path}", crate::twitch_api::HELIX_BASE)
    }

    /// The device login's replies: one pending poll, then the approved token, an affiliate
    /// channel, no predictions open and an accepted subscription.
    fn twitch_device_replies(fake: &FakeTwitch) {
        fake.reply(
            "POST",
            &oauth("device"),
            200,
            json!({"device_code": "dev-SECRET0", "user_code": "WDJB-MJHT",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 1}),
        );
        fake.reply(
            "POST",
            &oauth("token"),
            400,
            json!({"message": "authorization_pending"}),
        );
        fake.reply(
            "POST",
            &oauth("token"),
            200,
            json!({"access_token": "acc-SECRET1", "refresh_token": "ref-SECRET2",
                "scope": ["channel:manage:predictions"]}),
        );
        fake.reply(
            "GET",
            &helix("users"),
            200,
            json!({"data": [{"id": "100", "login": "bridgeplays", "display_name": "BridgePlays",
                "broadcaster_type": "affiliate"}]}),
        );
        fake.reply("GET", &helix("predictions"), 200, json!({"data": []}));
        fake.reply("POST", &helix("eventsub/subscriptions"), 202, Value::Null);
    }

    /// Runs the device login through the app until Twitch shows the account connected.
    async fn connect_twitch(app: &App, parts: &Parts) {
        twitch_device_replies(&parts.twitch);
        app.start_twitch().await;
        app.twitch_connect().await;
        for _ in 0..60 {
            if matches!(
                app.twitch().await.account,
                api::TwitchAccount::Connected { .. }
            ) {
                return;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        panic!("twitch never connected");
    }

    #[test]
    fn room_link_lists_my_team_mates_by_slot() {
        let mut state = SessionState {
            status: Status::Connected,
            room: "archipelago.gg:38281".into(),
            team: 0,
            slot: 2,
            ..SessionState::default()
        };
        state.players = BTreeMap::from([
            (1, "Ash".to_string()),
            (2, "Bridge".to_string()),
            (3, "Mara".to_string()),
        ]);
        assert_eq!(
            twitch_glue::room_link(&state),
            RoomLink::Connected {
                room: "archipelago.gg:38281#0#2".into(),
                own_slot: 2,
                others: vec![(1, "Ash".into()), (3, "Mara".into())],
            }
        );
        state.status = Status::Reconnecting;
        assert_eq!(twitch_glue::room_link(&state), RoomLink::Reconnecting);
        state.status = Status::Idle;
        assert_eq!(twitch_glue::room_link(&state), RoomLink::Gone);
    }

    #[tokio::test(start_paused = true)]
    async fn twitch_without_a_client_id_is_not_set_up() {
        let dir = temp_dir("twitch-not-set-up");
        let parts = Parts::new(&dir);
        let mut deps = parts.deps();
        deps.twitch_client_id = String::new();
        let app = App::with_deps(
            AppOptions {
                data_dir: dir.clone(),
                helper: None,
                sink: Recorder::new(),
            },
            deps,
        );
        assert_eq!(app.twitch().await.account, api::TwitchAccount::NotSetUp);
    }

    /// The leak test: no token or device code reaches a screen event, the settings file or the
    /// source of the Twitch code (no debug printing that could show one).
    #[tokio::test(start_paused = true)]
    async fn no_twitch_secret_reaches_the_screens_or_the_settings_file() {
        let dir = temp_dir("twitch-leak");
        let mut parts = Parts::new(&dir);
        parts.twitch_connector = FakeConnector::new(
            vec![FakeTransport::new(&[es_welcome("s1", 10).as_str()], false)],
            &[],
        );
        let sink = Recorder::new();
        let app = new_app(&dir, None, &sink, &parts);
        connect_twitch(&app, &parts).await;

        let events: Vec<String> = lock(&sink.0)
            .iter()
            .map(|event| serde_json::to_string(event).unwrap())
            .collect();
        assert!(events.iter().any(|text| text.contains("bridgeplays")));
        for text in &events {
            assert!(!text.contains("SECRET"), "secret in an event: {text}");
        }
        let settings = fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(
            !settings.contains("SECRET"),
            "secret in settings: {settings}"
        );
        assert!(settings.contains("bridgeplays"));

        let sources = [
            include_str!("twitch.rs"),
            include_str!("twitch_api.rs"),
            include_str!("twitch_auth.rs"),
            include_str!("twitch_feed.rs"),
            include_str!("twitch_net.rs"),
            include_str!("eventsub.rs"),
            include_str!("predictions.rs"),
            include_str!("app_twitch.rs"),
        ];
        for source in sources {
            for banned in ["println!", "eprintln!", "dbg!"] {
                assert!(!source.contains(banned), "{banned} in Twitch code");
            }
        }
        app.shutdown();
    }

    /// With the room joined, the session's link reaches the engine, so a question starts.
    #[tokio::test(start_paused = true)]
    async fn a_joined_room_lets_the_engine_start_a_prediction() {
        let dir = temp_dir("twitch-engine");
        let mut parts = Parts::new(&dir);
        parts.connector = FakeConnector::new(vec![FakeTransport::new(&HANDSHAKE, false)], &[]);
        parts.twitch_connector = FakeConnector::new(
            vec![FakeTransport::new(&[es_welcome("s1", 10).as_str()], false)],
            &[],
        );
        parts.twitch.reply(
            "POST",
            &helix("predictions"),
            200,
            json!({"data": [{"id": "p1", "status": "ACTIVE",
                "outcomes": [{"id": "o1", "title": "Yes"}, {"id": "o2", "title": "No"}]}]}),
        );
        let sink = Recorder::new();
        let app = new_app(&dir, Some(make_helper(&dir)), &sink, &parts);
        connect_twitch(&app, &parts).await;

        app.join(ADDRESS.into(), "Bridge".into(), None).await;
        wait_for_session(&app, |s| s.status == Status::Connected).await;
        app.twitch_start(api::TwitchQuestion::KeyItemSoon).await;
        for _ in 0..50 {
            if parts.twitch.count("POST", &helix("predictions")) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(parts.twitch.count("POST", &helix("predictions")), 1);
        app.shutdown();
    }

    // flows:
    mod flows_tests {
        use super::*;
        include!("flows_tests.rs");
    }
}
