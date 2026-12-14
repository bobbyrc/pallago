//! twitch: the client ID, login by device code, and token care. Tokens live only in the OS
//! keychain and in memory here; they never reach a log line, an error string, the settings file
//! or the screens. Refresh tokens are single-use, so one refresh runs at a time and the new pair
//! is saved to the keychain before the new access token is used.

use crate::seams::{Http, Keychain, KeychainError};
use std::sync::Arc;

/// pallago's Twitch application (a Public client). Public, not a secret.
pub const CLIENT_ID: &str = "7uskethifh5mxum4j3jhserwl03xg5";

/// The client ID to use: `CLIENT_ID`, or in debug builds `PALLAGO_TWITCH_CLIENT_ID` when set.
/// Empty means this build is not set up for Twitch.
pub fn client_id() -> String {
    if cfg!(debug_assertions) {
        if let Ok(id) = std::env::var("PALLAGO_TWITCH_CLIENT_ID") {
            return id.trim().to_string();
        }
    }
    CLIENT_ID.to_string()
}

/// Every scope this version needs. A later version adds to it; a login missing one is asked to
/// reconnect.
pub const REQUIRED_SCOPES: &[&str] = &["channel:manage:predictions"];

pub const OAUTH_BASE: &str = "https://id.twitch.tv/oauth2";

/// The keychain entry holding the token pair, as JSON `{"access":…,"refresh":…}`.
pub const KEYCHAIN_KEY: &str = "twitch";

/// The required scopes `granted` lacks.
pub fn missing_scopes(granted: &[String]) -> Vec<String> {
    REQUIRED_SCOPES
        .iter()
        .filter(|s| !granted.iter().any(|g| g == *s))
        .map(|s| s.to_string())
        .collect()
}

/// A token pair. `Debug` never prints the tokens.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens(..)")
    }
}

/// The start of a device code login. `Debug` never prints `device_code`.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl std::fmt::Debug for DeviceStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceStart")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DevicePoll {
    /// The streamer hasn't approved yet: poll again after the interval.
    Pending,
    /// Approved: the tokens and the scopes Twitch granted.
    Approved(Tokens, Vec<String>),
    /// The code expired or was refused: start again.
    Expired,
}

/// Who the token belongs to, from `/validate`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated {
    pub user_id: String,
    pub login: String,
    pub scopes: Vec<String>,
}

/// Errors are plain and token-free.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// Twitch couldn't be reached.
    Offline,
    /// Twitch no longer accepts the login: reconnect.
    SignedOut,
    Keychain(KeychainError),
    /// Twitch answered something unexpected: one plain sentence, no token.
    Refused(String),
}

/// `POST {OAUTH_BASE}/device`, form-encoded `client_id` and `scopes` (space-separated).
pub async fn start_device(http: &dyn Http, client_id: &str) -> Result<DeviceStart, AuthError> {
    let _ = (http, client_id);
    todo!("U4")
}

/// `POST {OAUTH_BASE}/token`, form-encoded `client_id`, `scopes`, `device_code` and
/// `grant_type=urn:ietf:params:oauth:grant-type:device_code`.
pub async fn poll_device(
    http: &dyn Http,
    client_id: &str,
    device_code: &str,
) -> Result<DevicePoll, AuthError> {
    let _ = (http, client_id, device_code);
    todo!("U4")
}

/// `GET {OAUTH_BASE}/validate` with `Authorization: OAuth <access>`. Ok(None) on 401.
pub async fn validate(http: &dyn Http, access: &str) -> Result<Option<Validated>, AuthError> {
    let _ = (http, access);
    todo!("U4")
}

/// `POST {OAUTH_BASE}/revoke`, form-encoded `client_id` and `token`. Best effort: errors ignored.
pub async fn revoke(http: &dyn Http, client_id: &str, token: &str) {
    let _ = (http, client_id, token);
    todo!("U4")
}

/// The token pair: in the keychain, and in memory once loaded. One refresh at a time.
pub struct TokenStore {
    // U4 adds its private fields here.
    _todo: (),
}

impl TokenStore {
    pub fn new(http: Arc<dyn Http>, keychain: Arc<dyn Keychain>, client_id: String) -> Arc<TokenStore> {
        let _ = (http, keychain, client_id);
        todo!("U4")
    }

    /// Reads the keychain. Ok(true) when a pair is stored.
    pub async fn load(&self) -> Result<bool, KeychainError> {
        todo!("U4")
    }

    /// Saves a new pair (after login) to the keychain, then keeps it in memory.
    pub async fn save(&self, tokens: Tokens) -> Result<(), KeychainError> {
        let _ = tokens;
        todo!("U4")
    }

    /// The current access token; waits while a refresh runs. None when signed out.
    pub async fn access(&self) -> Option<String> {
        todo!("U4")
    }

    /// Refreshes after `stale` got a 401. If the current access token is no longer `stale`,
    /// another caller already refreshed: returns Ok at once without a request.
    pub async fn refresh(&self, stale: &str) -> Result<(), AuthError> {
        let _ = stale;
        todo!("U4")
    }

    /// Forgets the pair: memory, then keychain.
    pub async fn forget(&self) -> Result<(), KeychainError> {
        todo!("U4")
    }

    /// Revokes the access token at Twitch (best effort), then forgets the pair.
    pub async fn revoke_and_forget(&self) -> Result<(), KeychainError> {
        todo!("U4")
    }
}
