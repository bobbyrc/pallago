//! twitch: the client ID, login by device code, and token care. Tokens live only in the OS
//! keychain and in memory here; they never reach a log line, an error string, the settings file
//! or the screens. Refresh tokens are single-use, so one refresh runs at a time and the new pair
//! is saved to the keychain before the new access token is used.

use crate::seams::{FetchError, Http, HttpRequest, Keychain, KeychainError};
use serde_json::{Value, json};
use std::sync::Arc;

/// pallago's Twitch application (a Public client). Public, not a secret.
pub const CLIENT_ID: &str = "7uskethifh5mxum4j3jhserwl03xg5";

/// The client ID to use: `CLIENT_ID`, or in debug builds `PALLAGO_TWITCH_CLIENT_ID` when set.
/// Empty means this build is not set up for Twitch.
pub fn client_id() -> String {
    if cfg!(debug_assertions)
        && let Ok(id) = std::env::var("PALLAGO_TWITCH_CLIENT_ID")
    {
        return id.trim().to_string();
    }
    CLIENT_ID.to_string()
}

/// Every scope this version needs. A later version adds to it; a login missing one is asked to
/// reconnect.
pub const REQUIRED_SCOPES: &[&str] = &["channel:manage:predictions"];

pub const OAUTH_BASE: &str = "https://id.twitch.tv/oauth2";

/// The keychain entry holding the token pair, as JSON `{"access":…,"refresh":…}`.
pub const KEYCHAIN_KEY: &str = "twitch";

/// The message for an answer whose shape pallago doesn't read. Shared with `twitch_api`.
pub(crate) const UNEXPECTED_ANSWER: &str = "Twitch didn't answer as expected.";

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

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

fn refused(message: &str) -> AuthError {
    AuthError::Refused(message.to_string())
}

fn scope_text() -> String {
    REQUIRED_SCOPES.join(" ")
}

/// Percent-encodes each key and value, and joins them with `&`. Used for form bodies and for
/// query strings.
pub(crate) fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{}={}", encode(key), encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A string field of a JSON object.
pub(crate) fn text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_string)
}

/// Sends `request`; returns the status and the body as JSON (`Null` when empty or not JSON).
async fn send_json(http: &dyn Http, request: HttpRequest) -> Result<(u16, Value), AuthError> {
    let response = http.send(request).await.map_err(|error| match error {
        FetchError::Offline => AuthError::Offline,
        FetchError::BadResponse => refused(UNEXPECTED_ANSWER),
    })?;
    let body = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    Ok((response.status, body))
}

async fn post_form(
    http: &dyn Http,
    url: &str,
    pairs: &[(&str, &str)],
) -> Result<(u16, Value), AuthError> {
    let request = HttpRequest {
        method: "POST",
        url: url.to_string(),
        headers: vec![(
            "Content-Type".to_string(),
            "application/x-www-form-urlencoded".to_string(),
        )],
        body: Some(form(pairs)),
    };
    send_json(http, request).await
}

fn message_of(body: &Value) -> Option<&str> {
    body["message"].as_str()
}

fn parse_device_start(body: &Value) -> Option<DeviceStart> {
    Some(DeviceStart {
        device_code: text(body, "device_code")?,
        user_code: text(body, "user_code")?,
        verification_uri: text(body, "verification_uri")?,
        expires_in: body["expires_in"].as_u64()?,
        interval: body["interval"].as_u64()?,
    })
}

/// The token pair and the granted scopes. `scope` is an array, or a space-separated string.
fn parse_tokens(body: &Value) -> Option<(Tokens, Vec<String>)> {
    let tokens = Tokens {
        access: text(body, "access_token")?,
        refresh: text(body, "refresh_token")?,
    };
    let scopes = match &body["scope"] {
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect(),
        Value::String(line) => line.split_whitespace().map(str::to_string).collect(),
        _ => Vec::new(),
    };
    Some((tokens, scopes))
}

fn parse_validated(body: &Value) -> Option<Validated> {
    let scopes = body["scopes"]
        .as_array()?
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    Some(Validated {
        user_id: text(body, "user_id")?,
        login: text(body, "login")?,
        scopes,
    })
}

/// The keychain value: `{"access":…,"refresh":…}`.
fn parse_stored(json: &str) -> Option<Tokens> {
    let value: Value = serde_json::from_str(json).ok()?;
    Some(Tokens {
        access: text(&value, "access")?,
        refresh: text(&value, "refresh")?,
    })
}

/// `POST {OAUTH_BASE}/device`, form-encoded `client_id` and `scopes` (space-separated).
pub async fn start_device(http: &dyn Http, client_id: &str) -> Result<DeviceStart, AuthError> {
    if client_id.is_empty() {
        return Err(refused("Twitch isn't set up in this build of pallago."));
    }
    let scopes = scope_text();
    let (status, body) = post_form(
        http,
        &format!("{OAUTH_BASE}/device"),
        &[("client_id", client_id), ("scopes", scopes.as_str())],
    )
    .await?;
    if status != 200 {
        return Err(refused("Twitch didn't start the login. Try again."));
    }
    parse_device_start(&body).ok_or_else(|| refused(UNEXPECTED_ANSWER))
}

/// `POST {OAUTH_BASE}/token`, form-encoded `client_id`, `scopes`, `device_code` and
/// `grant_type=urn:ietf:params:oauth:grant-type:device_code`.
pub async fn poll_device(
    http: &dyn Http,
    client_id: &str,
    device_code: &str,
) -> Result<DevicePoll, AuthError> {
    let scopes = scope_text();
    let (status, body) = post_form(
        http,
        &format!("{OAUTH_BASE}/token"),
        &[
            ("client_id", client_id),
            ("scopes", scopes.as_str()),
            ("device_code", device_code),
            ("grant_type", DEVICE_GRANT),
        ],
    )
    .await?;
    match status {
        200 => {
            let (tokens, scopes) = parse_tokens(&body).ok_or_else(|| refused(UNEXPECTED_ANSWER))?;
            Ok(DevicePoll::Approved(tokens, scopes))
        }
        400 => Ok(match message_of(&body) {
            Some("authorization_pending" | "slow_down") => DevicePoll::Pending,
            _ => DevicePoll::Expired,
        }),
        _ => Err(refused("Twitch didn't finish the login. Try again.")),
    }
}

/// `GET {OAUTH_BASE}/validate` with `Authorization: OAuth <access>`. Ok(None) on 401.
pub async fn validate(http: &dyn Http, access: &str) -> Result<Option<Validated>, AuthError> {
    let request = HttpRequest {
        method: "GET",
        url: format!("{OAUTH_BASE}/validate"),
        headers: vec![("Authorization".to_string(), format!("OAuth {access}"))],
        body: None,
    };
    let (status, body) = send_json(http, request).await?;
    match status {
        200 => parse_validated(&body)
            .map(Some)
            .ok_or_else(|| refused(UNEXPECTED_ANSWER)),
        401 => Ok(None),
        _ => Err(refused(UNEXPECTED_ANSWER)),
    }
}

/// `POST {OAUTH_BASE}/revoke`, form-encoded `client_id` and `token`. Best effort: errors ignored.
pub async fn revoke(http: &dyn Http, client_id: &str, token: &str) {
    let _ = post_form(
        http,
        &format!("{OAUTH_BASE}/revoke"),
        &[("client_id", client_id), ("token", token)],
    )
    .await;
}

/// The token pair: in the keychain, and in memory once loaded. One refresh at a time.
pub struct TokenStore {
    http: Arc<dyn Http>,
    keychain: Arc<dyn Keychain>,
    client_id: String,
    /// Held for the whole of a refresh, so nothing reads or replaces the pair mid-refresh.
    tokens: tokio::sync::Mutex<Option<Tokens>>,
}

impl TokenStore {
    pub fn new(
        http: Arc<dyn Http>,
        keychain: Arc<dyn Keychain>,
        client_id: String,
    ) -> Arc<TokenStore> {
        Arc::new(TokenStore {
            http,
            keychain,
            client_id,
            tokens: tokio::sync::Mutex::new(None),
        })
    }

    /// Runs one keychain call on a blocking thread, since the OS may stop to show a prompt. A
    /// failed thread counts as a failed keychain call.
    async fn on_keychain<T, F>(&self, op: F) -> Result<T, KeychainError>
    where
        T: Send + 'static,
        F: FnOnce(&dyn Keychain) -> Result<T, KeychainError> + Send + 'static,
    {
        let keychain = self.keychain.clone();
        tokio::task::spawn_blocking(move || op(keychain.as_ref()))
            .await
            .unwrap_or(Err(KeychainError::Failed))
    }

    /// Writes the pair to the keychain only; memory is the caller's to update.
    async fn write(&self, tokens: &Tokens) -> Result<(), KeychainError> {
        let json = json!({"access": tokens.access, "refresh": tokens.refresh}).to_string();
        self.on_keychain(move |keychain| keychain.set(KEYCHAIN_KEY, &json))
            .await
    }

    /// Reads the keychain. Ok(true) when a pair is stored.
    pub async fn load(&self) -> Result<bool, KeychainError> {
        let stored = self
            .on_keychain(|keychain| keychain.get(KEYCHAIN_KEY))
            .await?;
        match stored.as_deref().and_then(parse_stored) {
            Some(tokens) => {
                *self.tokens.lock().await = Some(tokens);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Saves a new pair (after login) to the keychain, then keeps it in memory.
    pub async fn save(&self, tokens: Tokens) -> Result<(), KeychainError> {
        self.write(&tokens).await?;
        *self.tokens.lock().await = Some(tokens);
        Ok(())
    }

    /// The current access token; waits while a refresh runs. None when signed out.
    pub async fn access(&self) -> Option<String> {
        self.tokens
            .lock()
            .await
            .as_ref()
            .map(|tokens| tokens.access.clone())
    }

    /// Refreshes after `stale` got a 401. If the current access token is no longer `stale`,
    /// another caller already refreshed: returns Ok at once without a request.
    pub async fn refresh(&self, stale: &str) -> Result<(), AuthError> {
        let mut held = self.tokens.lock().await;
        let refresh_token = match held.as_ref() {
            None => return Err(AuthError::SignedOut),
            Some(current) if current.access != stale => return Ok(()),
            Some(current) => current.refresh.clone(),
        };
        let (status, body) = post_form(
            self.http.as_ref(),
            &format!("{OAUTH_BASE}/token"),
            &[
                ("client_id", self.client_id.as_str()),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.as_str()),
            ],
        )
        .await?;
        match status {
            200 => {
                let (renewed, _) = parse_tokens(&body).ok_or_else(|| refused(UNEXPECTED_ANSWER))?;
                // Saved before it is used: if the keychain refuses, the new pair is dropped.
                if let Err(error) = self.write(&renewed).await {
                    *held = None;
                    return Err(AuthError::Keychain(error));
                }
                *held = Some(renewed);
                Ok(())
            }
            400 | 401 => {
                *held = None;
                let _ = self
                    .on_keychain(|keychain| keychain.delete(KEYCHAIN_KEY))
                    .await;
                Err(AuthError::SignedOut)
            }
            _ => Err(refused("Twitch didn't renew the login.")),
        }
    }

    /// Forgets the pair: memory, then keychain.
    pub async fn forget(&self) -> Result<(), KeychainError> {
        *self.tokens.lock().await = None;
        self.on_keychain(|keychain| keychain.delete(KEYCHAIN_KEY))
            .await
    }

    /// Revokes both tokens at Twitch (best effort), then forgets the pair. The docs don't say that
    /// revoking the access token also ends the refresh token, so each is revoked.
    pub async fn revoke_and_forget(&self) -> Result<(), KeychainError> {
        let pair = self.tokens.lock().await.clone();
        if let Some(Tokens { access, refresh }) = pair {
            revoke(self.http.as_ref(), &self.client_id, &access).await;
            revoke(self.http.as_ref(), &self.client_id, &refresh).await;
        }
        self.forget().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeKeychain, FakeTwitch};

    const DEVICE_URL: &str = "https://id.twitch.tv/oauth2/device";
    const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";
    const VALIDATE_URL: &str = "https://id.twitch.tv/oauth2/validate";
    const REVOKE_URL: &str = "https://id.twitch.tv/oauth2/revoke";

    fn pair() -> Tokens {
        Tokens {
            access: "acc-1".to_string(),
            refresh: "ref-1".to_string(),
        }
    }

    fn store(twitch: &Arc<FakeTwitch>, keychain: &Arc<FakeKeychain>) -> Arc<TokenStore> {
        TokenStore::new(twitch.clone(), keychain.clone(), "client-1".to_string())
    }

    fn device_start_json() -> Value {
        json!({
            "device_code": "dev-1",
            "expires_in": 1800,
            "interval": 5,
            "user_code": "ABCD-EFGH",
            "verification_uri": "https://www.twitch.tv/activate",
        })
    }

    fn sent(twitch: &FakeTwitch, index: usize) -> std::collections::BTreeMap<String, String> {
        FakeTwitch::form(&twitch.requests()[index])
    }

    #[tokio::test(start_paused = true)]
    async fn device_start_sends_client_id_and_scopes_and_parses_the_answer() {
        let twitch = FakeTwitch::new();
        twitch.reply("POST", DEVICE_URL, 200, device_start_json());

        let start = start_device(twitch.as_ref(), "client-1").await.unwrap();
        assert_eq!(start.device_code, "dev-1");
        assert_eq!(start.user_code, "ABCD-EFGH");
        assert_eq!(start.verification_uri, "https://www.twitch.tv/activate");
        assert_eq!(start.expires_in, 1800);
        assert_eq!(start.interval, 5);

        let form = sent(&twitch, 0);
        assert_eq!(form["client_id"], "client-1");
        assert_eq!(form["scopes"], scope_text());
    }

    #[tokio::test(start_paused = true)]
    async fn empty_client_id_is_refused_without_a_request() {
        let twitch = FakeTwitch::new();
        let result = start_device(twitch.as_ref(), "").await;
        assert_eq!(
            result.unwrap_err(),
            refused("Twitch isn't set up in this build of pallago.")
        );
        assert!(twitch.requests().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn poll_reports_pending_for_authorization_pending_and_slow_down() {
        for message in ["authorization_pending", "slow_down"] {
            let twitch = FakeTwitch::new();
            twitch.reply(
                "POST",
                TOKEN_URL,
                400,
                json!({"status": 400, "message": message}),
            );
            let poll = poll_device(twitch.as_ref(), "client-1", "dev-1").await;
            assert_eq!(poll.unwrap(), DevicePoll::Pending);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn poll_approves_with_scopes_as_an_array_or_a_string() {
        let array = FakeTwitch::new();
        array.reply(
            "POST",
            TOKEN_URL,
            200,
            json!({
                "access_token": "acc-1",
                "refresh_token": "ref-1",
                "scope": ["channel:manage:predictions"],
                "token_type": "bearer",
            }),
        );
        let poll = poll_device(array.as_ref(), "client-1", "dev-1").await;
        assert_eq!(
            poll.unwrap(),
            DevicePoll::Approved(pair(), vec!["channel:manage:predictions".to_string()])
        );
        let form = sent(&array, 0);
        assert_eq!(form["device_code"], "dev-1");
        assert_eq!(form["grant_type"], DEVICE_GRANT);

        let string = FakeTwitch::new();
        string.reply(
            "POST",
            TOKEN_URL,
            200,
            json!({
                "access_token": "acc-1",
                "refresh_token": "ref-1",
                "scope": "channel:manage:predictions other:scope",
            }),
        );
        let poll = poll_device(string.as_ref(), "client-1", "dev-1").await;
        assert_eq!(
            poll.unwrap(),
            DevicePoll::Approved(
                pair(),
                vec![
                    "channel:manage:predictions".to_string(),
                    "other:scope".to_string()
                ]
            )
        );
    }

    #[tokio::test(start_paused = true)]
    async fn poll_reports_expired_for_other_400s() {
        let twitch = FakeTwitch::new();
        twitch.reply(
            "POST",
            TOKEN_URL,
            400,
            json!({"status": 400, "message": "invalid device code"}),
        );
        let poll = poll_device(twitch.as_ref(), "client-1", "dev-1").await;
        assert_eq!(poll.unwrap(), DevicePoll::Expired);
    }

    #[test]
    fn missing_scopes_lists_what_was_not_granted() {
        assert_eq!(
            missing_scopes(&[]),
            vec!["channel:manage:predictions".to_string()]
        );
        let granted: Vec<String> = REQUIRED_SCOPES.iter().map(|s| s.to_string()).collect();
        assert!(missing_scopes(&granted).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn validate_reads_the_login_and_sends_the_oauth_header() {
        let twitch = FakeTwitch::new();
        twitch.reply(
            "GET",
            VALIDATE_URL,
            200,
            json!({
                "client_id": "client-1",
                "login": "streamer",
                "scopes": ["channel:manage:predictions"],
                "user_id": "42",
                "expires_in": 3000,
            }),
        );
        let validated = validate(twitch.as_ref(), "acc-1").await.unwrap();
        assert_eq!(
            validated,
            Some(Validated {
                user_id: "42".to_string(),
                login: "streamer".to_string(),
                scopes: vec!["channel:manage:predictions".to_string()],
            })
        );
        assert_eq!(
            FakeTwitch::header(&twitch.requests()[0], "Authorization").as_deref(),
            Some("OAuth acc-1")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn validate_is_none_for_a_401() {
        let twitch = FakeTwitch::new();
        twitch.reply(
            "GET",
            VALIDATE_URL,
            401,
            json!({"status": 401, "message": "invalid access token"}),
        );
        assert_eq!(validate(twitch.as_ref(), "acc-1").await.unwrap(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn save_then_load_on_a_fresh_store_reads_the_same_pair() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        store(&twitch, &keychain).save(pair()).await.unwrap();

        let fresh = store(&twitch, &keychain);
        assert!(fresh.load().await.unwrap());
        assert_eq!(fresh.access().await.as_deref(), Some("acc-1"));
    }

    #[tokio::test(start_paused = true)]
    async fn load_with_nothing_stored_is_false() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        assert!(!tokens.load().await.unwrap());
        assert_eq!(tokens.access().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_save_keeps_nothing_in_memory() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain.set_fail(true);
        let tokens = store(&twitch, &keychain);
        assert_eq!(tokens.save(pair()).await, Err(KeychainError::Failed));
        assert_eq!(tokens.access().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_refused_signs_out_and_deletes_the_keychain_entry() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();
        twitch.reply(
            "POST",
            TOKEN_URL,
            400,
            json!({"status": 400, "message": "Invalid refresh token"}),
        );

        assert_eq!(tokens.refresh("acc-1").await, Err(AuthError::SignedOut));
        assert_eq!(tokens.access().await, None);
        assert_eq!(keychain.stored(KEYCHAIN_KEY), None);
    }

    #[tokio::test(start_paused = true)]
    async fn successful_refresh_saves_the_new_pair_and_sends_no_secret() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();
        twitch.reply(
            "POST",
            TOKEN_URL,
            200,
            json!({"access_token": "acc-2", "refresh_token": "ref-2", "scope": []}),
        );

        assert_eq!(tokens.refresh("acc-1").await, Ok(()));
        assert_eq!(tokens.access().await.as_deref(), Some("acc-2"));
        let stored: Value = serde_json::from_str(&keychain.stored(KEYCHAIN_KEY).unwrap()).unwrap();
        assert_eq!(stored["access"], "acc-2");
        assert_eq!(stored["refresh"], "ref-2");

        let form = sent(&twitch, 0);
        assert_eq!(form["grant_type"], "refresh_token");
        assert_eq!(form["refresh_token"], "ref-1");
        assert!(!form.contains_key("client_secret"));
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_with_a_stale_token_sends_no_request() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();

        assert_eq!(tokens.refresh("acc-0").await, Ok(()));
        assert_eq!(twitch.count("POST", TOKEN_URL), 0);
        assert_eq!(tokens.access().await.as_deref(), Some("acc-1"));
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_that_cannot_be_saved_drops_the_new_pair() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();
        keychain.set_fail(true);
        twitch.reply(
            "POST",
            TOKEN_URL,
            200,
            json!({"access_token": "acc-2", "refresh_token": "ref-2"}),
        );

        assert_eq!(
            tokens.refresh("acc-1").await,
            Err(AuthError::Keychain(KeychainError::Failed))
        );
        assert_eq!(tokens.access().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn offline_refresh_keeps_the_pair() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();
        twitch.fail("POST", TOKEN_URL, FetchError::Offline);

        assert_eq!(tokens.refresh("acc-1").await, Err(AuthError::Offline));
        assert_eq!(tokens.access().await.as_deref(), Some("acc-1"));
    }

    #[tokio::test(start_paused = true)]
    async fn revoke_and_forget_revokes_then_clears_the_keychain() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();

        tokens.revoke_and_forget().await.unwrap();

        assert_eq!(twitch.count("POST", REVOKE_URL), 2);
        let revoked: Vec<String> = (0..2)
            .map(|i| {
                let form = sent(&twitch, i);
                assert_eq!(form["client_id"], "client-1");
                form["token"].clone()
            })
            .collect();
        assert_eq!(revoked, ["acc-1", "ref-1"]);
        assert_eq!(keychain.stored(KEYCHAIN_KEY), None);
        assert_eq!(tokens.access().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn revoke_and_forget_still_forgets_when_either_revoke_fails() {
        for failing in [0, 1] {
            let twitch = FakeTwitch::new();
            let keychain = FakeKeychain::new();
            let tokens = store(&twitch, &keychain);
            tokens.save(pair()).await.unwrap();
            if failing == 0 {
                twitch.fail("POST", REVOKE_URL, FetchError::Offline);
                twitch.reply("POST", REVOKE_URL, 200, Value::Null);
            } else {
                twitch.reply("POST", REVOKE_URL, 200, Value::Null);
                twitch.reply("POST", REVOKE_URL, 400, json!({"message": "Invalid token"}));
            }

            tokens.revoke_and_forget().await.unwrap();

            assert_eq!(twitch.count("POST", REVOKE_URL), 2, "failing {failing}");
            assert_eq!(keychain.stored(KEYCHAIN_KEY), None);
            assert_eq!(tokens.access().await, None);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn no_secret_appears_in_debug_output_or_errors() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let tokens = store(&twitch, &keychain);
        tokens.save(pair()).await.unwrap();

        twitch.reply("POST", DEVICE_URL, 200, device_start_json());
        let start = start_device(twitch.as_ref(), "client-1").await.unwrap();
        twitch.reply("POST", TOKEN_URL, 500, Value::Null);
        let poll_error = poll_device(twitch.as_ref(), "client-1", "dev-1")
            .await
            .unwrap_err();
        twitch.reply(
            "POST",
            TOKEN_URL,
            400,
            json!({"status": 400, "message": "Invalid refresh token"}),
        );
        let refresh_error = tokens.refresh("acc-1").await.unwrap_err();

        let debug = [
            format!("{:?}", pair()),
            format!("{start:?}"),
            format!("{poll_error:?}"),
            format!("{refresh_error:?}"),
        ]
        .join(" ");
        for secret_prefix in ["acc-", "ref-", "dev-"] {
            assert!(!debug.contains(secret_prefix), "{debug}");
        }
    }
}
