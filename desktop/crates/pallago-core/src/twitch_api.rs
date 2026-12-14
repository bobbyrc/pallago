//! twitch: the Helix requests pallago makes, each with the user's token. A 401 refreshes the
//! token once and retries once.

use crate::eventsub::Subscription;
use crate::predictions::PredictionStatus;
use crate::seams::Http;
use crate::twitch_auth::TokenStore;
use std::sync::Arc;

pub const HELIX_BASE: &str = "https://api.twitch.tv/helix";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// No token, or Twitch refused the refresh: reconnect.
    SignedOut,
    Offline,
    /// Twitch refused the request: its status and its `message`, which never holds a token.
    Refused { status: u16, message: String },
}

impl ApiError {
    /// Create Prediction refused because the channel already runs one.
    pub fn is_busy(&self) -> bool {
        todo!("U4")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TwitchUser {
    pub id: String,
    pub login: String,
    pub display_name: String,
    /// "affiliate", "partner" or "".
    pub broadcaster_type: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prediction {
    pub id: String,
    pub status: PredictionStatus,
    /// In the order they were created.
    pub outcome_ids: Vec<String>,
}

pub struct Helix {
    // U4 adds its private fields here.
    _todo: (),
}

impl Helix {
    pub fn new(http: Arc<dyn Http>, tokens: Arc<TokenStore>, client_id: String) -> Helix {
        let _ = (http, tokens, client_id);
        todo!("U4")
    }

    /// `GET /users` (the token's own user).
    pub async fn user(&self) -> Result<TwitchUser, ApiError> {
        todo!("U4")
    }

    /// `POST /predictions`.
    pub async fn create_prediction(
        &self,
        broadcaster_id: &str,
        title: &str,
        outcomes: &[String],
        window_seconds: u32,
    ) -> Result<Prediction, ApiError> {
        let _ = (broadcaster_id, title, outcomes, window_seconds);
        todo!("U4")
    }

    /// `PATCH /predictions` with status RESOLVED (and `winning_outcome_id`) or CANCELED.
    pub async fn end_prediction(
        &self,
        broadcaster_id: &str,
        id: &str,
        winning_outcome_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let _ = (broadcaster_id, id, winning_outcome_id);
        todo!("U4")
    }

    /// `GET /predictions?broadcaster_id=…&first=1`, or `&id=…` for one: the most recent, or None.
    pub async fn prediction(
        &self,
        broadcaster_id: &str,
        id: Option<&str>,
    ) -> Result<Option<Prediction>, ApiError> {
        let _ = (broadcaster_id, id);
        todo!("U4")
    }

    /// `POST /eventsub/subscriptions` with the websocket transport. 202 and 409 are success.
    pub async fn subscribe(&self, session_id: &str, subscription: &Subscription) -> Result<(), ApiError> {
        let _ = (session_id, subscription);
        todo!("U4")
    }
}
