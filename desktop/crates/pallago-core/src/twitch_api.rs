//! twitch: the Helix requests pallago makes, each with the user's token. A 401 refreshes the
//! token once and retries once.

use crate::eventsub::Subscription;
use crate::predictions::PredictionStatus;
use crate::seams::{FetchError, Http, HttpRequest, HttpResponse};
use crate::twitch_auth::{AuthError, TokenStore, UNEXPECTED_ANSWER, form, text};
use serde_json::{Value, json};
use std::sync::Arc;

pub const HELIX_BASE: &str = "https://api.twitch.tv/helix";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// No token, or Twitch refused the refresh: reconnect.
    SignedOut,
    Offline,
    /// Twitch refused the request: its status and its `message`, which never holds a token.
    Refused {
        status: u16,
        message: String,
    },
}

impl ApiError {
    /// Create Prediction refused because the channel already runs one.
    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            ApiError::Refused { status: 400, message } if message.to_lowercase().contains("already")
        )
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
    http: Arc<dyn Http>,
    tokens: Arc<TokenStore>,
    client_id: String,
}

/// An answer whose shape pallago doesn't read.
fn unexpected() -> ApiError {
    ApiError::Refused {
        status: 200,
        message: UNEXPECTED_ANSWER.to_string(),
    }
}

/// A 2xx answer's body as JSON; any other status is a refusal carrying Twitch's `message`.
fn finish(response: HttpResponse) -> Result<Value, ApiError> {
    let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    if (200..300).contains(&response.status) {
        return Ok(body);
    }
    let message = body["message"].as_str().unwrap_or("").to_string();
    Err(ApiError::Refused {
        status: response.status,
        message,
    })
}

fn parse_user(body: &Value) -> Option<TwitchUser> {
    let data = body["data"].get(0)?;
    Some(TwitchUser {
        id: text(data, "id")?,
        login: text(data, "login")?,
        display_name: text(data, "display_name")?,
        broadcaster_type: text(data, "broadcaster_type")?,
    })
}

fn status_of(status: Option<&str>) -> Result<PredictionStatus, ApiError> {
    match status {
        Some("ACTIVE") => Ok(PredictionStatus::Active),
        Some("LOCKED") => Ok(PredictionStatus::Locked),
        Some("RESOLVED") => Ok(PredictionStatus::Resolved),
        Some("CANCELED") => Ok(PredictionStatus::Canceled),
        _ => Err(unexpected()),
    }
}

/// The first prediction in a `data` list.
fn parse_prediction(body: &Value) -> Result<Prediction, ApiError> {
    let data = body["data"].get(0).ok_or_else(unexpected)?;
    let outcome_ids = data["outcomes"]
        .as_array()
        .ok_or_else(unexpected)?
        .iter()
        .map(|outcome| text(outcome, "id").ok_or_else(unexpected))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Prediction {
        id: text(data, "id").ok_or_else(unexpected)?,
        status: status_of(data["status"].as_str())?,
        outcome_ids,
    })
}

impl Helix {
    pub fn new(http: Arc<dyn Http>, tokens: Arc<TokenStore>, client_id: String) -> Helix {
        Helix {
            http,
            tokens,
            client_id,
        }
    }

    /// `GET /users` (the token's own user).
    pub async fn user(&self) -> Result<TwitchUser, ApiError> {
        let body = self.call("GET", "/users", None).await?;
        parse_user(&body).ok_or_else(unexpected)
    }

    /// `POST /predictions`.
    pub async fn create_prediction(
        &self,
        broadcaster_id: &str,
        title: &str,
        outcomes: &[String],
        window_seconds: u32,
    ) -> Result<Prediction, ApiError> {
        let body = json!({
            "broadcaster_id": broadcaster_id,
            "title": title,
            "outcomes": outcomes.iter().map(|outcome| json!({"title": outcome})).collect::<Vec<_>>(),
            "prediction_window": window_seconds,
        });
        let answer = self.call("POST", "/predictions", Some(body)).await?;
        let data = answer["data"].get(0).ok_or_else(unexpected)?;
        let replied = data["outcomes"]
            .as_array()
            .ok_or_else(unexpected)?
            .iter()
            .map(|outcome| {
                Ok((
                    text(outcome, "id").ok_or_else(unexpected)?,
                    text(outcome, "title").ok_or_else(unexpected)?,
                ))
            })
            .collect::<Result<Vec<(String, String)>, ApiError>>()?;
        // Twitch may reply in any order, so match each sent title to its reply entry.
        let outcome_ids = outcomes
            .iter()
            .map(|title| {
                replied
                    .iter()
                    .find(|(_, reply_title)| reply_title == title)
                    .map(|(id, _)| id.clone())
                    .ok_or_else(unexpected)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Prediction {
            id: text(data, "id").ok_or_else(unexpected)?,
            status: status_of(data["status"].as_str())?,
            outcome_ids,
        })
    }

    /// `PATCH /predictions` with status RESOLVED (and `winning_outcome_id`) or CANCELED.
    pub async fn end_prediction(
        &self,
        broadcaster_id: &str,
        id: &str,
        winning_outcome_id: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut body = json!({
            "broadcaster_id": broadcaster_id,
            "id": id,
            "status": if winning_outcome_id.is_some() { "RESOLVED" } else { "CANCELED" },
        });
        if let Some(outcome) = winning_outcome_id {
            body["winning_outcome_id"] = json!(outcome);
        }
        self.call("PATCH", "/predictions", Some(body)).await?;
        Ok(())
    }

    /// `GET /predictions?broadcaster_id=…&first=1`, or `&id=…` for one: the most recent, or None.
    pub async fn prediction(
        &self,
        broadcaster_id: &str,
        id: Option<&str>,
    ) -> Result<Option<Prediction>, ApiError> {
        let query = match id {
            Some(id) => form(&[("broadcaster_id", broadcaster_id), ("id", id)]),
            None => form(&[("broadcaster_id", broadcaster_id), ("first", "1")]),
        };
        let body = self
            .call("GET", &format!("/predictions?{query}"), None)
            .await?;
        match body["data"].as_array() {
            Some(list) if list.is_empty() => Ok(None),
            Some(_) => parse_prediction(&body).map(Some),
            None => Err(unexpected()),
        }
    }

    /// `POST /eventsub/subscriptions` with the websocket transport. 202 and 409 are success.
    pub async fn subscribe(
        &self,
        session_id: &str,
        subscription: &Subscription,
    ) -> Result<(), ApiError> {
        let body = json!({
            "type": subscription.kind,
            "version": subscription.version,
            "condition": subscription.condition,
            "transport": {"method": "websocket", "session_id": session_id},
        });
        match self
            .call("POST", "/eventsub/subscriptions", Some(body))
            .await
        {
            Ok(_) | Err(ApiError::Refused { status: 409, .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// One Helix request. On a 401 the token is refreshed and the request is sent once more.
    async fn call(
        &self,
        method: &'static str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, ApiError> {
        let access = self.tokens.access().await.ok_or(ApiError::SignedOut)?;
        let response = self.send(method, path, body.as_ref(), &access).await?;
        if response.status != 401 {
            return finish(response);
        }

        match self.tokens.refresh(&access).await {
            Ok(()) => {}
            Err(AuthError::SignedOut | AuthError::Keychain(_)) => {
                return Err(ApiError::SignedOut);
            }
            Err(AuthError::Offline) => return Err(ApiError::Offline),
            Err(AuthError::Refused(message)) => {
                return Err(ApiError::Refused {
                    status: 401,
                    message,
                });
            }
        }

        let access = self.tokens.access().await.ok_or(ApiError::SignedOut)?;
        let response = self.send(method, path, body.as_ref(), &access).await?;
        if response.status == 401 {
            return Err(ApiError::SignedOut);
        }
        finish(response)
    }

    async fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        access: &str,
    ) -> Result<HttpResponse, ApiError> {
        let mut headers = vec![
            ("Authorization".to_string(), format!("Bearer {access}")),
            ("Client-Id".to_string(), self.client_id.clone()),
        ];
        let body = body.map(Value::to_string);
        if body.is_some() {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        self.http
            .send(HttpRequest {
                method,
                url: format!("{HELIX_BASE}{path}"),
                headers,
                body,
            })
            .await
            .map_err(|error| match error {
                FetchError::Offline => ApiError::Offline,
                FetchError::BadResponse => ApiError::Refused {
                    status: 0,
                    message: UNEXPECTED_ANSWER.to_string(),
                },
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{FakeKeychain, FakeTwitch};
    use crate::twitch_auth::Tokens;
    use std::time::Duration;

    const USERS: &str = "https://api.twitch.tv/helix/users";
    const PREDICTIONS: &str = "https://api.twitch.tv/helix/predictions";
    const SUBSCRIPTIONS: &str = "https://api.twitch.tv/helix/eventsub/subscriptions";
    const TOKEN: &str = "https://id.twitch.tv/oauth2/token";

    /// Helix with `acc-1` / `ref-1` saved, as after a login.
    async fn signed_in(
        twitch: &Arc<FakeTwitch>,
        keychain: &Arc<FakeKeychain>,
    ) -> (Helix, Arc<TokenStore>) {
        let tokens = TokenStore::new(twitch.clone(), keychain.clone(), "client-1".to_string());
        tokens
            .save(Tokens {
                access: "acc-1".to_string(),
                refresh: "ref-1".to_string(),
            })
            .await
            .unwrap();
        let helix = Helix::new(twitch.clone(), tokens.clone(), "client-1".to_string());
        (helix, tokens)
    }

    fn refresh_ok(twitch: &FakeTwitch, access: &str) {
        twitch.reply(
            "POST",
            TOKEN,
            200,
            json!({
                "access_token": access,
                "refresh_token": "ref-2",
                "scope": ["channel:manage:predictions"],
                "token_type": "bearer",
            }),
        );
    }

    fn unauthorized() -> Value {
        json!({"error": "Unauthorized", "status": 401, "message": "invalid access token"})
    }

    fn users_json() -> Value {
        json!({"data": [{
            "id": "42",
            "login": "streamer",
            "display_name": "Streamer",
            "broadcaster_type": "affiliate",
        }]})
    }

    fn prediction_json(status: &str) -> Value {
        json!({"data": [{
            "id": "pred-1",
            "status": status,
            "outcomes": [{"id": "out-1", "title": "Yes"}, {"id": "out-2", "title": "No"}],
            "prediction_window": 60,
        }]})
    }

    fn body_of(request: &HttpRequest) -> Value {
        serde_json::from_str(request.body.as_deref().unwrap()).unwrap()
    }

    fn authorization(request: &HttpRequest) -> Option<String> {
        FakeTwitch::header(request, "Authorization")
    }

    #[tokio::test(start_paused = true)]
    async fn user_sends_bearer_and_client_id_and_parses_the_broadcaster_type() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("GET", USERS, 200, users_json());

        let user = helix.user().await.unwrap();
        assert_eq!(
            user,
            TwitchUser {
                id: "42".to_string(),
                login: "streamer".to_string(),
                display_name: "Streamer".to_string(),
                broadcaster_type: "affiliate".to_string(),
            }
        );
        let request = &twitch.requests()[0];
        assert_eq!(authorization(request).as_deref(), Some("Bearer acc-1"));
        assert_eq!(
            FakeTwitch::header(request, "Client-Id").as_deref(),
            Some("client-1")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn two_401s_at_once_refresh_once_and_retry_with_the_new_token() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("GET", USERS, 401, unauthorized());
        twitch.reply("GET", USERS, 401, unauthorized());
        twitch.reply("GET", USERS, 200, users_json());
        refresh_ok(&twitch, "acc-new");
        // The first GETs are answered late, so both 401s land before either refresh starts.
        twitch.delay("GET", USERS, Duration::from_millis(100));
        twitch.delay("POST", TOKEN, Duration::from_secs(1));

        let (first, second) = tokio::join!(helix.user(), helix.user());
        assert!(first.is_ok());
        assert!(second.is_ok());

        assert_eq!(twitch.count("POST", TOKEN), 1);
        let form = FakeTwitch::form(&twitch.requests()[2]);
        assert_eq!(form["grant_type"], "refresh_token");

        let auths: Vec<String> = twitch
            .requests()
            .iter()
            .filter(|request| request.url == USERS)
            .filter_map(authorization)
            .collect();
        assert_eq!(auths.len(), 4);
        assert_eq!(auths[..2], ["Bearer acc-1", "Bearer acc-1"]);
        assert_eq!(auths[2..], ["Bearer acc-new", "Bearer acc-new"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_401_after_a_refresh_signs_out_with_one_refresh() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("GET", USERS, 401, unauthorized());
        refresh_ok(&twitch, "acc-new");

        assert_eq!(helix.user().await, Err(ApiError::SignedOut));
        assert_eq!(twitch.count("POST", TOKEN), 1);
        assert_eq!(twitch.count("GET", USERS), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refresh_that_cannot_be_saved_is_never_used() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, tokens) = signed_in(&twitch, &keychain).await;
        keychain.set_fail(true);
        twitch.reply("GET", USERS, 401, unauthorized());
        refresh_ok(&twitch, "acc-new");

        assert_eq!(helix.user().await, Err(ApiError::SignedOut));
        assert_eq!(tokens.access().await, None);
        let sent_new = twitch
            .requests()
            .iter()
            .any(|request| authorization(request).as_deref() == Some("Bearer acc-new"));
        assert!(!sent_new);
    }

    #[tokio::test(start_paused = true)]
    async fn create_prediction_sends_the_outcomes_and_returns_the_ids() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("POST", PREDICTIONS, 200, prediction_json("ACTIVE"));

        let prediction = helix
            .create_prediction(
                "42",
                "Will it rain?",
                &["Yes".to_string(), "No".to_string()],
                60,
            )
            .await
            .unwrap();
        assert_eq!(
            prediction,
            Prediction {
                id: "pred-1".to_string(),
                status: PredictionStatus::Active,
                outcome_ids: vec!["out-1".to_string(), "out-2".to_string()],
            }
        );

        let request = &twitch.requests()[0];
        let body = body_of(request);
        assert_eq!(body["broadcaster_id"], "42");
        assert_eq!(body["title"], "Will it rain?");
        assert_eq!(body["outcomes"][0]["title"], "Yes");
        assert_eq!(body["outcomes"][1]["title"], "No");
        assert_eq!(body["prediction_window"], 60);
        assert_eq!(
            FakeTwitch::header(request, "Content-Type").as_deref(),
            Some("application/json")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn create_prediction_orders_ids_by_sent_title_not_reply_order() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply(
            "POST",
            PREDICTIONS,
            200,
            json!({"data": [{
                "id": "pred-1",
                "status": "ACTIVE",
                "outcomes": [{"id": "out-2", "title": "No"}, {"id": "out-1", "title": "Yes"}],
            }]}),
        );

        let prediction = helix
            .create_prediction(
                "42",
                "Will it rain?",
                &["Yes".to_string(), "No".to_string()],
                60,
            )
            .await
            .unwrap();
        assert_eq!(
            prediction.outcome_ids,
            vec!["out-1".to_string(), "out-2".to_string()]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn create_prediction_with_a_sent_title_missing_from_the_reply_is_unexpected() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply(
            "POST",
            PREDICTIONS,
            200,
            json!({"data": [{
                "id": "pred-1",
                "status": "ACTIVE",
                "outcomes": [{"id": "out-1", "title": "Yes"}, {"id": "out-3", "title": "Maybe"}],
            }]}),
        );

        let error = helix
            .create_prediction(
                "42",
                "Will it rain?",
                &["Yes".to_string(), "No".to_string()],
                60,
            )
            .await
            .unwrap_err();
        assert_eq!(error, unexpected());
    }

    #[tokio::test(start_paused = true)]
    async fn a_busy_channel_is_recognised() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply(
            "POST",
            PREDICTIONS,
            400,
            json!({
                "error": "Bad Request",
                "status": 400,
                "message": "The broadcaster already has a prediction that's running.",
            }),
        );

        let error = helix
            .create_prediction("42", "Again?", &["Yes".to_string()], 60)
            .await
            .unwrap_err();
        assert!(error.is_busy());
    }

    #[tokio::test(start_paused = true)]
    async fn end_prediction_resolves_with_the_winning_outcome() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("PATCH", PREDICTIONS, 200, prediction_json("RESOLVED"));

        helix
            .end_prediction("42", "pred-1", Some("out-2"))
            .await
            .unwrap();
        let body = body_of(&twitch.requests()[0]);
        assert_eq!(body["broadcaster_id"], "42");
        assert_eq!(body["id"], "pred-1");
        assert_eq!(body["status"], "RESOLVED");
        assert_eq!(body["winning_outcome_id"], "out-2");
    }

    #[tokio::test(start_paused = true)]
    async fn end_prediction_without_a_winner_cancels_it() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("PATCH", PREDICTIONS, 200, prediction_json("CANCELED"));

        helix.end_prediction("42", "pred-1", None).await.unwrap();
        let body = body_of(&twitch.requests()[0]);
        assert_eq!(body["status"], "CANCELED");
        assert!(body.get("winning_outcome_id").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn prediction_asks_for_the_latest_one_and_handles_empty_and_locked() {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("GET", PREDICTIONS, 200, prediction_json("LOCKED"));

        let latest = helix.prediction("42", None).await.unwrap().unwrap();
        assert_eq!(latest.status, PredictionStatus::Locked);
        assert_eq!(
            twitch.requests()[0].url,
            "https://api.twitch.tv/helix/predictions?broadcaster_id=42&first=1"
        );

        let by_id = helix.prediction("42", Some("pred 1")).await;
        assert!(by_id.is_ok());
        assert_eq!(
            twitch.requests()[1].url,
            "https://api.twitch.tv/helix/predictions?broadcaster_id=42&id=pred%201"
        );

        let empty = FakeTwitch::new();
        empty.reply("GET", PREDICTIONS, 200, json!({"data": []}));
        let (helix, _) = signed_in(&empty, &FakeKeychain::new()).await;
        assert_eq!(helix.prediction("42", None).await, Ok(None));
    }

    async fn subscribe_answer(status: u16, body: Value) -> Result<(), ApiError> {
        let twitch = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (helix, _) = signed_in(&twitch, &keychain).await;
        twitch.reply("POST", SUBSCRIPTIONS, status, body);
        let subscription = Subscription {
            kind: "channel.prediction.begin".to_string(),
            version: "1".to_string(),
            condition: json!({"broadcaster_user_id": "42"}),
        };
        let result = helix.subscribe("sess-1", &subscription).await;
        if status == 202 {
            let body = body_of(&twitch.requests()[0]);
            assert_eq!(body["type"], "channel.prediction.begin");
            assert_eq!(body["version"], "1");
            assert_eq!(body["condition"]["broadcaster_user_id"], "42");
            assert_eq!(body["transport"]["method"], "websocket");
            assert_eq!(body["transport"]["session_id"], "sess-1");
        }
        result
    }

    #[tokio::test(start_paused = true)]
    async fn subscribe_sends_the_websocket_transport_and_accepts_202_and_409() {
        assert_eq!(subscribe_answer(202, json!({"data": []})).await, Ok(()));
        assert_eq!(
            subscribe_answer(
                409,
                json!({"error": "Conflict", "status": 409, "message": "exists"})
            )
            .await,
            Ok(())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn subscribe_refuses_other_statuses() {
        let result = subscribe_answer(
            403,
            json!({"error": "Forbidden", "status": 403, "message": "missing scope"}),
        )
        .await;
        assert_eq!(
            result,
            Err(ApiError::Refused {
                status: 403,
                message: "missing scope".to_string(),
            })
        );
    }
}
