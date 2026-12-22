//! recipes: the app's side of PC game recipes (`recipe`, `recipe_setup`): finding the game,
//! the checklist, setup and Remove, and Play. A child of `app`, so it shares `Inner`.

use super::{App, Inner, lock};
use crate::api::RecentRoom;
use crate::api::{
    self, ConnectionStatus, Event, HostPhase, HostView, RecipeGame, RecipeLeft, RecipePlan,
    RecipeProgress, RecipeRemoval, RecipeRow, RecipeRowKind, RecipeRunView, RecipeStatus,
    RecipeView,
};
use crate::recipe::{self, Recipe, RecipeError, world_matches};
use crate::recipe_setup::{self, Folders, Loader, Room};
use crate::room_link::{JoinTarget, parse_join_target};
use crate::session::session_view;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;

/// What the screens see change while recipes work.
#[derive(Default)]
pub(super) struct RecipesState {
    /// By recipe id: a few words while it downloads, sets up or removes.
    busy: BTreeMap<String, String>,
    error: BTreeMap<String, String>,
    /// Recipes whose game Play started and is still running.
    pub(super) running: BTreeSet<String>,
    /// Each game's Archipelago world version, once the catalog has said.
    world_versions: Option<BTreeMap<String, String>>,
    // game-info: each game's docstring, learned with the world versions.
    descriptions: BTreeMap<String, String>,
    /// The password of the room last joined, so Play can fill it in. Kept in memory only.
    join_password: Option<String>,
    // runfix-setup:
    /// By recipe id: the stage last sent while busy.
    progress: BTreeMap<String, RecipeProgress>,
}

const NO_ARCHIPELAGO: &str =
    "pallago's copy of Archipelago isn't installed, so it can't check this recipe.";

impl Inner {
    pub(super) fn remember_join_password(&self, password: Option<String>) {
        lock(&self.recipes).join_password = password;
    }

    fn recipe_text(&self, id: &str) -> Option<&str> {
        self.recipe_texts.iter().map(String::as_str).find(|text| {
            serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v.get("id")?.as_str().map(|i| i == id))
                .unwrap_or(false)
        })
    }

    /// The recipe for this OS and its hash; errors are plain sentences.
    fn recipe(&self, id: &str) -> Result<(Recipe, String), String> {
        let text = self
            .recipe_text(id)
            .ok_or_else(|| "pallago has no recipe for that game.".to_string())?;
        let hash = crate::community::sha256_hex(text.as_bytes());
        match recipe::parse(text, self.os) {
            Ok(recipe) => Ok((recipe, hash)),
            Err(RecipeError::Unsupported) => Err(format!(
                "pallago can't set this game up on {} yet.",
                self.os.this_machine()
            )),
            Err(RecipeError::Invalid(why)) => {
                eprintln!("pallago: recipe {id} is invalid: {why}");
                Err("This recipe is broken, so pallago won't use it.".to_string())
            }
        }
    }

    async fn world_versions(&self) -> Option<BTreeMap<String, String>> {
        if let Some(known) = lock(&self.recipes).world_versions.clone() {
            return Some(known);
        }
        let reply = self
            .catalog
            .as_ref()?
            .games(self.catalog_cache("games-3.json").as_deref())
            .await
            .ok()?;
        {
            let mut state = lock(&self.recipes);
            state.world_versions = Some(reply.world_versions.clone());
            state.descriptions = reply.descriptions;
        }
        Some(reply.world_versions)
    }

    /// Why the recipe can't be used with this Pallago, if it can't.
    async fn mismatch(&self, recipe: &Recipe) -> Option<String> {
        let Some(versions) = self.world_versions().await else {
            return Some(NO_ARCHIPELAGO.to_string());
        };
        match versions.get(&recipe.game) {
            None => Some(format!(
                "This pallago's Archipelago doesn't have {}.",
                recipe.game
            )),
            Some(v) if !world_matches(&recipe.world, v) => Some(format!(
                "The recipe is for version {} of Archipelago's {} world; this pallago has {v}.",
                recipe.world, recipe.game
            )),
            Some(_) => None,
        }
    }

    /// The chosen folder while it still holds the game, else the first Steam install that does.
    fn game_folder(&self, recipe: &Recipe) -> Option<PathBuf> {
        let chosen = lock(&self.settings).recipe_folders.get(&recipe.id).cloned();
        if let Some(chosen) = chosen.map(PathBuf::from)
            && recipe::has_marker(&chosen, &recipe.marker)
        {
            return Some(chosen);
        }
        let paths = &self.retroarch;
        recipe.steam_app.and_then(|app| {
            recipe::find_in_steam(paths.os, &paths.home, &paths.env, app)
                .into_iter()
                .find(|f| recipe::has_marker(f, &recipe.marker))
        })
    }

    fn folders(&self, id: &str, game: PathBuf) -> Folders {
        Folders {
            game,
            data: self.data_dir.join("recipes").join(id),
            cache: self.data_dir.join("cache").join("recipes"),
            logs: self.data_dir.join("logs").join("recipes").join(id),
        }
    }

    /// The recipe, its hash and its folders, ready to set up; or why not.
    async fn usable(&self, id: &str) -> Result<(Recipe, String, Folders), String> {
        let (recipe, hash) = self.recipe(id)?;
        if let Some(message) = self.mismatch(&recipe).await {
            return Err(message);
        }
        let game = self
            .game_folder(&recipe)
            .ok_or_else(|| format!("pallago couldn't find {}. Choose its folder.", recipe.game))?;
        let folders = self.folders(id, game);
        Ok((recipe, hash, folders))
    }

    async fn recipe_status(
        &self,
        id: &str,
    ) -> (
        RecipeStatus,
        Option<(Recipe, Folders, recipe_setup::SetupCheck)>,
    ) {
        let (recipe, hash) = match self.recipe(id) {
            Ok(found) => found,
            Err(_) if self.recipe_text(id).is_some() => return (RecipeStatus::Unsupported, None),
            Err(message) => return (RecipeStatus::Mismatch { message }, None),
        };
        if let Some(message) = self.mismatch(&recipe).await {
            return (RecipeStatus::Mismatch { message }, None);
        }
        let Some(game) = self.game_folder(&recipe) else {
            return (RecipeStatus::NotFound, None);
        };
        let folders = self.folders(id, game);
        let check = recipe_setup::check(&recipe, &hash, &folders);
        let status = if check.complete && check.mod_ready {
            RecipeStatus::Ready
        } else if check.journal.is_some() {
            RecipeStatus::SetUpAgain
        } else {
            RecipeStatus::Found
        };
        (status, Some((recipe, folders, check)))
    }

    async fn recipe_view(&self, id: &str) -> RecipeView {
        let (status, found) = self.recipe_status(id).await;
        let game = self
            .recipe_text(id)
            .and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
            .and_then(|v| v.get("game")?.as_str().map(str::to_string))
            .unwrap_or_default();
        let (address, slot, password, joined) = self.suggested_room(&game);
        let leftovers = recipe_setup::pending_leftovers(&self.folders(id, PathBuf::new()).data)
            .map(|l| l.paths)
            .unwrap_or_default();
        let state = lock(&self.recipes);
        let mut view = RecipeView {
            id: id.to_string(),
            game: game.clone(),
            status: status.clone(),
            folder: None,
            rows: Vec::new(),
            address,
            slot,
            password,
            leftovers,
            note: String::new(),
            manual: true,
            busy: state.busy.get(id).cloned(),
            error: state.error.get(id).cloned(),
            running: state.running.contains(id),
            set_up: false,
            // runfix-setup:
            owns: Vec::new(),
            owns_note: String::new(),
            joined,
            progress: state
                .busy
                .contains_key(id)
                .then(|| state.progress.get(id).cloned())
                .flatten(),
        };
        drop(state);
        if matches!(
            status,
            RecipeStatus::Unsupported | RecipeStatus::Mismatch { .. }
        ) {
            return view;
        }
        let folder_row = |done: bool, detail: String| RecipeRow {
            kind: RecipeRowKind::Folder,
            done,
            title: "Game folder".into(),
            detail,
        };
        let Some((recipe, folders, check)) = found else {
            view.rows.push(folder_row(
                false,
                format!("pallago couldn't find {game}. Choose the folder it's installed in."),
            ));
            return view;
        };
        view.note = recipe.note.clone();
        // runfix-setup:
        view.owns = recipe.owns.clone();
        view.owns_note = recipe.owns_note.clone();
        view.manual = recipe.connect == recipe::Connect::Manual;
        view.folder = Some(folders.game.to_string_lossy().into_owned());
        view.set_up = check.journal.is_some();
        view.rows.push(folder_row(
            true,
            folders.game.to_string_lossy().into_owned(),
        ));
        let loader_row = |done: bool, detail: String| RecipeRow {
            kind: RecipeRowKind::Loader,
            done,
            title: "Mod loader".into(),
            detail,
        };
        let version = |v: &Option<String>| v.clone().unwrap_or_else(|| "unknown".into());
        match &check.loader {
            Loader::NotNeeded => {}
            Loader::Missing => view.rows.push(loader_row(
                false,
                if check.journal.is_some() {
                    "It's gone from the game folder, perhaps after a game update. Set up again.".into()
                } else {
                    "pallago installs it when you set up.".into()
                },
            )),
            Loader::Ours => view.rows.push(loader_row(true, "Installed by pallago".into())),
            Loader::Theirs { version: v, ok: true } => view.rows.push(loader_row(
                true,
                format!("Yours (version {}). pallago uses it as it is.", version(v)),
            )),
            Loader::Theirs { version: v, ok: false } => view.rows.push(loader_row(
                false,
                format!(
                    "Yours is version {}, too old for the Archipelago mod. Update it yourself, then open this again.",
                    version(v)
                ),
            )),
        }
        let kept_wrong = check
            .journal
            .iter()
            .flat_map(|j| j.kept.iter())
            .find(|k| !k.matches());
        let mod_detail = match (kept_wrong, &check.journal) {
            (Some(k), _) => format!(
                "You already have {} ({}); pallago won't change it. Archipelago needs version {}: update or remove it yourself.",
                k.folder,
                k.version
                    .as_deref()
                    .map_or("no version".to_string(), |v| format!("version {v}")),
                k.wanted.as_deref().unwrap_or("?")
            ),
            (None, Some(j)) if !j.kept.is_empty() && check.mod_ready => {
                format!("Yours, in {}. pallago uses it as it is.", j.kept[0].folder)
            }
            (None, Some(_)) if check.mod_ready => "Downloaded, checked and installed".into(),
            (None, Some(_)) => "Some of its files are missing. Set up again.".into(),
            (None, None) => "pallago downloads it and checks it when you set up.".into(),
        };
        view.rows.push(RecipeRow {
            kind: RecipeRowKind::Mod,
            done: check.mod_ready,
            title: "Archipelago mod".into(),
            detail: mod_detail,
        });
        view
    }

    /// The room's address, slot and password for Play to fill in (see `suggest_room`), and
    /// whether pallago is in a game of this title now.
    fn suggested_room(&self, game: &str) -> (String, String, String, bool) {
        let session = session_view(&lock(&self.store), api::TrackerFilter::All);
        let joined = matches!(
            session.status,
            ConnectionStatus::Connected | ConnectionStatus::Reconnecting
        );
        let password = lock(&self.recipes)
            .join_password
            .clone()
            .unwrap_or_default();
        // runfix-setup:
        let in_this_game = joined && session.game == game;
        let connected = joined.then_some((session.game, session.room, session.slot_name, password));
        let recent = lock(&self.settings).recent_rooms.clone();
        let (address, slot, password) = suggest_room(game, connected, &self.host.view(), &recent);
        (address, slot, password, in_this_game)
    }

    // runfix-setup:
    /// Keeps each stage of the work on `id` and sends it, when the stage or its whole percent
    /// changes: a download reports every chunk, which is far too often for the screens.
    fn reporter(&self, id: &str) -> impl Fn(RecipeProgress) + Send + Sync + '_ {
        let id = id.to_string();
        move |p: RecipeProgress| {
            let percent = |p: &RecipeProgress| (p.total > 0).then(|| p.done * 100 / p.total);
            let mut state = lock(&self.recipes);
            let same = state
                .progress
                .get(&id)
                .is_some_and(|old| old.stage == p.stage && percent(old) == percent(&p));
            if same {
                return;
            }
            state.progress.insert(id.clone(), p.clone());
            drop(state);
            self.sink.emit(Event::RecipeProgress {
                id: id.clone(),
                progress: p,
            });
        }
    }

    async fn emit_recipe(&self, id: &str) {
        let view = self.recipe_view(id).await;
        self.sink.emit(Event::Recipe(view));
    }

    /// Marks the recipe busy, checked and set under one lock so two clicks can't both start.
    /// Nothing changes the game folder while the game runs.
    fn claim(&self, id: &str, words: &str) -> Result<(), String> {
        let mut state = lock(&self.recipes);
        if state.busy.contains_key(id) {
            return Err("pallago is already working on this game.".into());
        }
        if state.running.contains(id) {
            return Err("The game is running. Close it first.".into());
        }
        state.busy.insert(id.to_string(), words.to_string());
        state.error.remove(id);
        Ok(())
    }

    fn fail(&self, id: &str, error: &str) {
        lock(&self.recipes)
            .error
            .insert(id.to_string(), error.to_string());
    }

    /// The downloads the steps need, checked; the loader's are skipped when the player has one.
    async fn recipe_downloads(
        &self,
        recipe: &Recipe,
        folders: &Folders,
        all: bool,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let journal = recipe_setup::load_journal(&folders.data);
        let theirs = matches!(
            recipe_setup::loader_state(recipe, folders, journal.as_ref()),
            Loader::Theirs { .. }
        );
        let names = recipe_setup::needed_downloads(recipe, theirs && !all);
        recipe_setup::fetch_downloads(
            self.recipe_fetch.as_ref(),
            recipe,
            &names,
            &folders.cache,
            &self.reporter(&recipe.id),
        )
        .await
    }
}

fn removal_view(removal: recipe_setup::Removal) -> RecipeRemoval {
    RecipeRemoval {
        removed: removal.removed,
        restored: removal.restored,
        left: removal
            .left
            .into_iter()
            .map(|l| RecipeLeft {
                path: l.path,
                why: l.why,
            })
            .collect(),
        problem: removal.problem,
        matches: removal.matches,
    }
}

/// The room Play fills in: the one joined for this game (with the password it was joined with),
/// else the room Pallago hosts when it has a slot for this game (`localhost:<port>` when this
/// computer runs it), else the last room remembered for it.
pub(super) fn suggest_room(
    game: &str,
    connected: Option<(String, String, String, String)>,
    host: &HostView,
    recent: &[RecentRoom],
) -> (String, String, String) {
    if let Some((joined_game, room, slot, password)) = connected
        && joined_game == game
    {
        return (room, slot, password);
    }
    if let HostPhase::Hosted { game: hosted } = &host.phase
        && let Some(player) = host.players.iter().find(|p| p.game == game)
    {
        let address = match hosted.join_address.rsplit_once(':') {
            Some((_, port)) if hosted.on_this_computer => format!("localhost:{port}"),
            _ => hosted.join_address.clone(),
        };
        let password = hosted.password.clone().unwrap_or_default();
        return (address, player.name.clone(), password);
    }
    recent
        .iter()
        .find(|r| r.game == game)
        .map(|r| (r.target.clone(), r.name.clone(), String::new()))
        .unwrap_or_default()
}

/// Runs `work` with the recipe marked busy, records its error, and sends the new state.
async fn busy<T>(
    inner: &Arc<Inner>,
    id: &str,
    words: &str,
    work: impl Future<Output = Result<T, String>>,
) -> Result<T, String> {
    inner.claim(id, words)?;
    inner.emit_recipe(id).await;
    let result = work.await;
    lock(&inner.recipes).busy.remove(id);
    lock(&inner.recipes).progress.remove(id); // runfix-setup
    if let Err(error) = &result {
        inner.fail(id, error);
    }
    inner.emit_recipe(id).await;
    result
}

impl App {
    pub(super) async fn recipe_list(&self) -> Vec<RecipeGame> {
        let mut out = Vec::new();
        // game-info: asks the catalog, if it hasn't been, so the descriptions are known.
        let _ = self.inner.world_versions().await;
        let info = crate::library_info::overrides();
        let descriptions = lock(&self.inner.recipes).descriptions.clone();
        for text in &self.inner.recipe_texts {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
                continue;
            };
            let (Some(id), Some(game)) = (
                v.get("id").and_then(|i| i.as_str()),
                v.get("game").and_then(|g| g.as_str()),
            ) else {
                continue;
            };
            let (status, _) = self.inner.recipe_status(id).await;
            let helper_text = descriptions.get(game).map_or("", String::as_str);
            let (title, description) = crate::library_info::resolve(&info, game, helper_text);
            out.push(RecipeGame {
                id: id.to_string(),
                game: game.to_string(),
                title,
                description,
                status,
            });
        }
        out.sort_by_key(|g| g.game.to_lowercase());
        out
    }

    pub(super) async fn recipe_open_view(&self, id: String) -> Result<RecipeView, String> {
        self.inner
            .recipe_text(&id)
            .ok_or("pallago has no recipe for that game.")?;
        Ok(self.inner.recipe_view(&id).await)
    }

    pub(super) async fn recipe_folder(
        &self,
        id: String,
        path: String,
    ) -> Result<RecipeView, String> {
        let (recipe, _) = self.inner.recipe(&id)?;
        if !recipe::has_marker(std::path::Path::new(&path), &recipe.marker) {
            return Err(format!(
                "That folder doesn't hold {}. Choose the folder it's installed in, the one with {}.",
                recipe.game,
                recipe.marker.rsplit('/').next().unwrap_or_default()
            ));
        }
        self.inner
            .update_settings(|s| drop(s.recipe_folders.insert(id.clone(), path)));
        lock(&self.inner.recipes).error.remove(&id);
        self.inner.emit_recipe(&id).await;
        Ok(self.inner.recipe_view(&id).await)
    }

    pub(super) async fn recipe_plan(&self, id: String) -> Result<RecipePlan, String> {
        let inner = &self.inner;
        busy(inner, &id, "Downloading…", async {
            let (recipe, _, folders) = inner.usable(&id).await?;
            let downloads = inner.recipe_downloads(&recipe, &folders, false).await?;
            let preview = recipe_setup::preview(&recipe, &folders, &downloads)?;
            let mut notes = Vec::new();
            if let Some(Loader::Theirs { version, ok }) = &preview.existing_loader {
                let v = version.clone().unwrap_or_else(|| "unknown".into());
                notes.push(if *ok {
                    format!("Your own mod loader (version {v}) is already installed. pallago uses it as it is and won't remove it.")
                } else {
                    format!("Your own mod loader (version {v}) is too old for the Archipelago mod. pallago won't change it: update it yourself.")
                });
            }
            for kept in &preview.kept {
                notes.push(if kept.matches() {
                    format!("You already have {}, the same version. pallago uses it as it is.", kept.folder)
                } else {
                    format!(
                        "You already have {} ({}). pallago won't change it, and Play needs version {}.",
                        kept.folder,
                        kept.version.as_deref().map_or("no version".to_string(), |v| format!("version {v}")),
                        kept.wanted.as_deref().unwrap_or("?")
                    )
                });
            }
            Ok(RecipePlan {
                folder: folders.game.to_string_lossy().into_owned(),
                add: preview.add,
                replace: preview.replace,
                runs: preview
                    .runs
                    .into_iter()
                    .map(|r| RecipeRunView {
                        program: r.program,
                        release: r.release,
                        args: r.args,
                    })
                    .collect(),
                notes,
            })
        })
        .await
    }

    pub(super) async fn recipe_set_up(&self, id: String) -> Result<RecipeView, String> {
        let inner = &self.inner;
        busy(inner, &id, "Setting up…", async {
            let (recipe, hash, folders) = inner.usable(&id).await?;
            let downloads = inner.recipe_downloads(&recipe, &folders, false).await?;
            // shortcut: setup's file work (hashing the game folder) runs on this task; move it to
            // spawn_blocking if a game folder ever makes the window stutter.
            recipe_setup::install(
                &recipe,
                &hash,
                &folders,
                &downloads,
                inner.recipe_runner.as_ref(),
                &inner.reporter(&id),
            )
            .await
            .map(|_| ())
        })
        .await?;
        Ok(inner.recipe_view(&id).await)
    }

    pub(super) async fn recipe_take_out(&self, id: String) -> Result<RecipeRemoval, String> {
        let inner = &self.inner;
        busy(inner, &id, "Removing…", async {
            let (recipe, _) = inner.recipe(&id)?;
            let journal_game = {
                let folders = inner.folders(&id, PathBuf::new());
                recipe_setup::load_journal(&folders.data).map(|j| j.game)
            };
            let game = journal_game
                .or_else(|| inner.game_folder(&recipe))
                .ok_or("pallago hasn't set this game up.")?;
            let folders = inner.folders(&id, game);
            // The undo program's download, from the cache; without it Remove still undoes
            // Pallago's own files and says the program couldn't run.
            let downloads = inner
                .recipe_downloads(&recipe, &folders, true)
                .await
                .unwrap_or_default();
            let removal = recipe_setup::remove(
                &recipe,
                &folders,
                &downloads,
                inner.recipe_runner.as_ref(),
                &inner.reporter(&id),
            )
            .await;
            Ok(removal_view(removal))
        })
        .await
    }

    /// "Delete these too": what the last Remove left over.
    pub(super) async fn recipe_tidy(&self, id: String) -> Result<RecipeRemoval, String> {
        let inner = &self.inner;
        busy(inner, &id, "Deleting…", async {
            let data = inner.folders(&id, PathBuf::new()).data;
            // shortcut: hashing the game folder again runs on this task, as Remove's does.
            recipe_setup::delete_leftovers(&data).map(removal_view)
        })
        .await
    }

    pub(super) async fn recipe_keep(&self, id: String) -> Result<RecipeView, String> {
        let inner = &self.inner;
        busy(inner, &id, "Saving…", async {
            recipe_setup::keep_leftovers(&inner.folders(&id, PathBuf::new()).data);
            Ok(())
        })
        .await?;
        Ok(inner.recipe_view(&id).await)
    }

    pub(super) async fn recipe_start(
        &self,
        id: String,
        address: String,
        slot: String,
        password: String,
    ) -> Result<RecipeView, String> {
        let inner = &self.inner;
        busy(inner, &id, "Starting…", async {
            let (address, slot) = (address.trim().to_string(), slot.trim().to_string());
            if address.is_empty() || slot.is_empty() {
                return Err("Enter the address and your name first.".to_string());
            }
            let (recipe, hash, folders) = inner.usable(&id).await?;
            let check = recipe_setup::check(&recipe, &hash, &folders);
            if !(check.complete && check.mod_ready) {
                return Err("Set the game up first.".into());
            }
            // A room link becomes the host:port the game needs; the link is what is remembered.
            let (target, address) = match parse_join_target(&address) {
                Some(JoinTarget::Link(_)) => {
                    let found = inner.look_up_room(address).await?;
                    (found.target, found.address)
                }
                _ => (address.clone(), address),
            };
            let room = Room {
                address: address.clone(),
                slot: slot.clone(),
                password: password.clone(),
            };
            let spec = recipe_setup::prepare_launch(&recipe, &folders, &room)?;
            let ended = (inner.recipe_spawn)(&spec)
                .map_err(|e| format!("{} couldn't start: {e}", recipe.game))?;
            lock(&inner.recipes).running.insert(id.clone());
            let weak = Arc::downgrade(inner);
            let ended_id = id.clone();
            tokio::spawn(async move {
                ended.await;
                if let Some(inner) = weak.upgrade() {
                    lock(&inner.recipes).running.remove(&ended_id);
                    inner.emit_recipe(&ended_id).await;
                }
            });
            // Pallago's tracker follows the same slot, whatever the player types in the game.
            let password = (!password.is_empty()).then_some(password);
            // flows: a tracker already in this room as this slot keeps its connection.
            if !super::in_room_as(&inner.store, &address, &slot) {
                // As in `join`: a new join starts the tracker's filter over.
                *lock(&inner.filter) = None;
                let mine = inner.join_generation.fetch_add(1, SeqCst) + 1;
                let inner = inner.clone();
                tokio::spawn(async move {
                    // Disconnect or a newer join came first: this one is over.
                    if inner.join_generation.load(SeqCst) == mine {
                        inner.join_resolved(address, target, slot, password).await;
                    }
                });
            }
            Ok(())
        })
        .await?;
        Ok(inner.recipe_view(&id).await)
    }
}
