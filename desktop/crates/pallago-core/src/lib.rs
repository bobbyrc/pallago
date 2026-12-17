//! Pallago's logic: no Tauri, no UI. Ported from the former Swift `PallagoCore`, file for file.
//! `api` is the contract with the screens; `App` implements it for the whole app.

pub mod ap_client;
#[rustfmt::skip] // byte-identical to the coordinator's frozen copy; never reformat it
pub mod api;
pub mod app;
pub mod availability;
pub mod catalog;
pub mod community;
pub mod data_folder;
pub mod helper;
pub mod host;
pub mod library;
// library-frontend:
pub mod game_files;
pub mod library_art;
pub mod library_info;
pub mod packets;
pub mod platform;
pub mod play_checklist;
pub mod play_supervisor;
pub mod process;
pub mod regions;
pub mod room_link;
pub mod seams;
pub mod session;
mod settings;
// overlay:
pub mod overlay;
pub mod overlay_server;
// recipes:
pub mod recipe;
pub mod recipe_setup;
pub mod retroarch_install;
// snes-sni:
pub mod sni;
// twitch:
pub mod eventsub;
pub mod predictions;
pub mod twitch;
pub mod twitch_api;
pub mod twitch_auth;
pub(crate) mod twitch_feed;
pub mod twitch_net;
// flows:
pub mod games;
mod run_titles;

#[cfg(test)]
pub(crate) mod testing;

pub use app::{App, AppOptions};
