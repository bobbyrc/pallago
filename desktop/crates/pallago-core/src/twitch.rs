//! twitch: the service the app holds. It keeps the Twitch login, the Helix requests, the event
//! stream and the prediction engine together. Inputs from the room, from Twitch and from the
//! streamer go into `predictions::Engine`; the commands it returns become Twitch requests. The app
//! reads a `TwitchView`. What is saved is `TwitchSaved`, which never holds a token.

use crate::api::{PredictionSettings, TwitchAccount, TwitchQuestion, TwitchView};
use crate::eventsub::{
    EventStream, StreamEvent, SubscribeFn, Subscription, TwitchNotice, prediction_subscriptions,
};
use crate::predictions::{
    Command, Engine, Input, PredictionStatus, RoomEvent, RoomLink, StuckReading, TwitchInput,
};
use crate::seams::{BoxFuture, Connector, Http, Keychain, KeychainError, Notify};
use crate::twitch_api::{ApiError, Helix, TwitchUser};
use crate::twitch_auth::{
    AuthError, DevicePoll, DeviceStart, TokenStore, Tokens, Validated, missing_scopes, poll_device,
    start_device, validate,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, interval_at, sleep, timeout};

const NOT_SET_UP: &str = "Twitch isn't set up in this build of pallago.";
const CONNECT_FIRST: &str = "Connect Twitch first.";
const RECONNECT: &str = "Reconnect Twitch to grant new permissions.";
const AFFILIATE_ONLY: &str = "Twitch offers predictions only to Affiliates and Partners.";
const KEYCHAIN_DOWN: &str =
    "pallago can't use this computer's keychain, so it can't keep a Twitch login.";
const SIGNED_OUT: &str = "Twitch no longer accepts this login. Connect again.";
const OFFLINE: &str = "Twitch couldn't be reached. Check your connection and try again.";
const EXPIRED: &str = "The code expired before you entered it. Connect again.";
const SAVE_FAILED: &str = "pallago couldn't save the login in the keychain.";
const NO_ACCOUNT: &str = "pallago couldn't read your Twitch account. Try again.";
const UNREACHABLE: &str = "Twitch couldn't be reached.";
const NOT_CONNECTED: &str = "Twitch isn't connected.";
const NO_LONGER_ACCEPTS: &str = "Twitch no longer accepts this login.";
/// shortcut: Twitch sent an empty refusal message, so pallago shows this instead.
const REFUSED: &str = "Twitch refused the request.";
const TICK: Duration = Duration::from_secs(1);
const HOURLY: Duration = Duration::from_secs(3600);
const RETRY: Duration = Duration::from_secs(30);
/// How long a shutdown waits for the prediction to be cancelled at Twitch.
const SETTLE: Duration = Duration::from_secs(3);

/// What pallago remembers about Twitch in its settings file. Never a token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TwitchSaved {
    pub user_id: Option<String>,
    pub login: String,
    pub display_name: String,
    /// "affiliate", "partner" or "".
    pub broadcaster_type: String,
    pub scopes: Vec<String>,
    pub predictions: PredictionSettings,
    pub auto: BTreeSet<TwitchQuestion>,
    pub paused: bool,
    /// pallago's open prediction, so the next start can cancel it if Twitch still shows it open.
    pub open_prediction: Option<String>,
}

pub type SaveFn = Arc<dyn Fn(TwitchSaved) + Send + Sync>;

pub struct TwitchDeps {
    pub http: Arc<dyn Http>,
    pub keychain: Arc<dyn Keychain>,
    pub connector: Arc<dyn Connector>,
    /// Empty: this build is not set up for Twitch.
    pub client_id: String,
    pub eventsub_url: String,
}

#[derive(Clone)]
pub struct TwitchService {
    inner: Arc<Svc>,
}

/// The account as the service tracks it. `view` turns it into a `TwitchAccount`.
enum Account {
    NotSetUp,
    KeychainUnavailable,
    Disconnected,
    Waiting {
        user_code: String,
        verification_uri: String,
    },
    Connected {
        user: TwitchUser,
        scopes: Vec<String>,
    },
    SignedOut,
}

struct SvcState {
    account: Account,
    account_error: Option<String>,
    /// Bumped by connect, cancel_connect and disconnect, so a running login poll can tell it was
    /// cancelled.
    login_generation: u64,
    stream: Option<EventStream>,
    saved: TwitchSaved,
    /// Set when the saved account was shown without Twitch: the login is checked again every 30 s.
    retry_login: bool,
}

struct Svc {
    deps: TwitchDeps,
    tokens: Arc<TokenStore>,
    helix: Arc<Helix>,
    /// The engine's one clock, read in milliseconds since the service was made.
    clock: Instant,
    engine: Mutex<Engine>,
    state: Mutex<SvcState>,
    save: SaveFn,
    notify: Notify,
    last_link: Mutex<Option<RoomLink>>,
    last_stuck: Mutex<Option<StuckReading>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl TwitchService {
    pub fn new(
        deps: TwitchDeps,
        saved: TwitchSaved,
        save: SaveFn,
        notify: Notify,
    ) -> TwitchService {
        let tokens = TokenStore::new(
            deps.http.clone(),
            deps.keychain.clone(),
            deps.client_id.clone(),
        );
        let helix = Arc::new(Helix::new(
            deps.http.clone(),
            tokens.clone(),
            deps.client_id.clone(),
        ));
        let account = if deps.client_id.is_empty() {
            Account::NotSetUp
        } else {
            Account::Disconnected
        };
        let engine = Engine::new(saved.predictions, saved.auto.clone(), saved.paused);
        TwitchService {
            inner: Arc::new(Svc {
                deps,
                tokens,
                helix,
                clock: Instant::now(),
                engine: Mutex::new(engine),
                state: Mutex::new(SvcState {
                    account,
                    account_error: None,
                    login_generation: 0,
                    stream: None,
                    saved,
                    retry_login: false,
                }),
                save,
                notify,
                last_link: Mutex::new(None),
                last_stuck: Mutex::new(None),
                tasks: Mutex::new(Vec::new()),
            }),
        }
    }

    /// At app start: reads the keychain, checks the login, cancels a prediction left open by the
    /// last run, opens the event stream, and starts the 1 s tick and the hourly validation.
    pub async fn start(&self) {
        let svc = &self.inner;
        if svc.deps.client_id.is_empty() {
            (svc.notify)();
            return;
        }
        match svc.tokens.load().await {
            Err(KeychainError::Unavailable) => {
                svc.change(None, |st| {
                    st.account = Account::KeychainUnavailable;
                    st.account_error = Some(KEYCHAIN_DOWN.to_string());
                });
            }
            Err(KeychainError::Failed) | Ok(false) => {
                svc.change(None, |st| st.account = Account::Disconnected);
            }
            Ok(true) => svc.check_login().await,
        }
        let ticker = svc.clone();
        svc.track(tokio::spawn(async move {
            let mut every_second = interval(TICK);
            every_second.tick().await;
            loop {
                every_second.tick().await;
                ticker.feed(Input::Tick);
            }
        }));
        let validator = svc.clone();
        svc.track(tokio::spawn(async move {
            let mut hourly = interval_at(Instant::now() + HOURLY, HOURLY);
            loop {
                hourly.tick().await;
                validator.validate_now().await;
            }
        }));
        let retrier = svc.clone();
        svc.track(tokio::spawn(async move {
            let mut every_retry = interval_at(Instant::now() + RETRY, RETRY);
            loop {
                every_retry.tick().await;
                retrier.retry().await;
            }
        }));
        (svc.notify)();
    }

    pub fn view(&self) -> TwitchView {
        let svc = &self.inner;
        let now = svc.now_ms();
        let (account, account_error, blocked) = {
            let st = svc.state.lock().unwrap();
            (
                account_view(&st.account),
                st.account_error.clone(),
                blocked_by(&st.account),
            )
        };
        let engine = svc.engine.lock().unwrap();
        TwitchView {
            account,
            account_error,
            questions: engine.questions(blocked.as_deref(), now),
            settings: engine.settings(),
            paused: engine.paused(),
            now: engine.now_view(now),
            recent: engine.recent(),
            notice: engine.notice(),
        }
    }

    /// Starts the device code login. The view then shows the code to enter at Twitch.
    pub async fn connect(&self) {
        let svc = &self.inner;
        if svc.deps.client_id.is_empty() {
            return;
        }
        let mine = {
            let mut st = svc.state.lock().unwrap();
            if matches!(
                st.account,
                Account::Waiting { .. } | Account::Connected { .. }
            ) {
                return;
            }
            st.login_generation += 1;
            st.account_error = None;
            st.login_generation
        };
        (svc.notify)();
        match start_device(svc.deps.http.as_ref(), &svc.deps.client_id).await {
            Ok(start) => {
                let waiting = Account::Waiting {
                    user_code: start.user_code.clone(),
                    verification_uri: start.verification_uri.clone(),
                };
                if svc.change(Some(mine), |st| st.account = waiting) {
                    svc.spawn_login(mine, start);
                }
            }
            Err(AuthError::Refused(message)) => {
                svc.change(Some(mine), |st| st.account_error = Some(message));
            }
            Err(_) => {
                svc.change(Some(mine), |st| {
                    st.account_error = Some(OFFLINE.to_string())
                });
            }
        }
    }

    pub async fn cancel_connect(&self) {
        self.inner.change(None, |st| {
            if matches!(st.account, Account::Waiting { .. }) {
                st.login_generation += 1;
                st.account = Account::Disconnected;
            }
        });
    }

    /// Cancels pallago's open prediction, revokes the token at Twitch and forgets it.
    pub async fn disconnect(&self) {
        let svc = &self.inner;
        svc.change(None, |st| st.login_generation += 1);
        svc.feed(Input::Twitch(TwitchInput::Ready(false)));
        svc.feed_inline(Input::Cancel).await;
        let _ = timeout(SETTLE, svc.settle()).await;
        svc.stop_stream();
        let forgot = svc.tokens.revoke_and_forget().await;
        svc.change(None, |st| {
            st.account_error = None;
            st.account = match forgot {
                Err(KeychainError::Unavailable) => Account::KeychainUnavailable,
                _ => Account::Disconnected,
            };
            if matches!(st.account, Account::KeychainUnavailable) {
                st.account_error = Some(KEYCHAIN_DOWN.to_string());
            }
            st.retry_login = false;
            forget_user(&mut st.saved);
            (svc.save)(st.saved.clone());
        });
        svc.feed(Input::Twitch(TwitchInput::Ready(false)));
    }

    pub async fn start_question(&self, question: TwitchQuestion) {
        self.inner.feed(Input::Start(question));
    }

    pub async fn cancel(&self) {
        self.inner.feed(Input::Cancel);
    }

    pub async fn set_auto(&self, question: TwitchQuestion, on: bool) {
        self.inner.feed(Input::Auto(question, on));
    }

    pub async fn set_settings(&self, settings: PredictionSettings) {
        self.inner.feed(Input::Settings(settings));
    }

    pub async fn pause(&self, paused: bool) {
        self.inner.feed(Input::Pause(paused));
    }

    /// After every session change: the feed's events, the room link and the stuck meter. Only
    /// what changed is fed, in this order.
    pub fn room(&self, events: Vec<RoomEvent>, link: RoomLink, stuck: StuckReading) {
        let svc = &self.inner;
        if replace_if_changed(&svc.last_link, &link) {
            svc.feed(Input::Link(link));
        }
        for event in events {
            svc.feed(Input::Room(event));
        }
        if replace_if_changed(&svc.last_stuck, &stuck) {
            svc.feed(Input::Stuck(stuck));
        }
    }

    /// On quit: cancels the open prediction (waits at most 3 s) and closes the event stream.
    pub async fn shutdown(&self) {
        let svc = &self.inner;
        let _ = timeout(SETTLE, async {
            // Ready(false) stops new starts, auto-start included; it leaves an open one alone.
            svc.feed(Input::Twitch(TwitchInput::Ready(false)));
            svc.feed_inline(Input::Quit).await;
            svc.settle().await;
        })
        .await;
        svc.stop_stream();
        for task in svc.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

impl Svc {
    fn now_ms(&self) -> i64 {
        self.clock.elapsed().as_millis() as i64
    }

    /// Runs `edit` under the state lock, unless `mine` is a login generation that has since been
    /// superseded. Then notifies. Returns whether `edit` ran.
    fn change(&self, mine: Option<u64>, edit: impl FnOnce(&mut SvcState)) -> bool {
        let applied = {
            let mut st = self.state.lock().unwrap();
            let current = mine.is_none_or(|generation| generation == st.login_generation);
            if current {
                edit(&mut st);
            }
            current
        };
        (self.notify)();
        applied
    }

    fn generation(&self) -> u64 {
        self.state.lock().unwrap().login_generation
    }

    fn user(&self) -> Option<TwitchUser> {
        let st = self.state.lock().unwrap();
        match &st.account {
            Account::Connected { user, .. } => Some(user.clone()),
            _ => None,
        }
    }

    fn is_connected(&self) -> bool {
        let st = self.state.lock().unwrap();
        matches!(st.account, Account::Connected { .. })
    }

    fn track(&self, task: JoinHandle<()>) {
        let mut tasks = self.tasks.lock().unwrap();
        tasks.retain(|t| !t.is_finished());
        tasks.push(task);
    }

    fn stop_stream(&self) {
        let stream = self.state.lock().unwrap().stream.take();
        if let Some(stream) = stream {
            stream.stop();
        }
    }

    /// Applies `input` to the engine, saves what changed, and returns the commands for Twitch.
    fn step(&self, input: Input) -> Vec<Command> {
        let now = self.now_ms();
        let (commands, before, open, settings, auto, paused) = {
            let mut engine = self.engine.lock().unwrap();
            let before = engine.open_id();
            let commands = engine.step(input, now);
            (
                commands,
                before,
                engine.open_id(),
                engine.settings(),
                engine.auto(),
                engine.paused(),
            )
        };
        {
            let mut st = self.state.lock().unwrap();
            let connected = matches!(st.account, Account::Connected { .. });
            let saved = &mut st.saved;
            let mut dirty = false;
            // A prediction the engine let go of is forgotten only with a live login: while Twitch
            // is unreachable the record stays, so the next check can still cancel it.
            match &open {
                Some(_) if saved.open_prediction != open => {
                    saved.open_prediction = open.clone();
                    dirty = true;
                }
                None if before.is_some() && connected && saved.open_prediction == before => {
                    saved.open_prediction = None;
                    dirty = true;
                }
                _ => {}
            }
            if saved.predictions != settings {
                saved.predictions = settings;
                dirty = true;
            }
            if saved.auto != auto {
                saved.auto = auto;
                dirty = true;
            }
            if saved.paused != paused {
                saved.paused = paused;
                dirty = true;
            }
            if dirty {
                (self.save)(saved.clone());
            }
        }
        (self.notify)();
        commands
    }

    /// Applies `input` and runs its commands in a task of their own.
    fn feed(self: &Arc<Self>, input: Input) {
        let commands = self.step(input);
        if !commands.is_empty() {
            self.track(tokio::spawn(execute_all(self.clone(), commands)));
        }
    }

    /// Applies `input` and runs its commands before returning.
    async fn feed_inline(self: &Arc<Self>, input: Input) {
        let commands = self.step(input);
        execute_all(self.clone(), commands).await;
    }

    /// Reads the saved login at app start: validates it, reads the account and opens the stream.
    async fn check_login(self: &Arc<Self>) {
        self.state.lock().unwrap().retry_login = false;
        let scopes = match self.validated().await {
            Ok(validated) => validated.scopes,
            Err(AuthError::SignedOut) => {
                self.sign_out().await;
                return;
            }
            Err(_) => {
                self.fall_back_to_saved();
                return;
            }
        };
        let user = match self.helix.user().await {
            Ok(user) => user,
            Err(ApiError::SignedOut) => {
                self.sign_out().await;
                return;
            }
            Err(_) => {
                self.fall_back_to_saved();
                return;
            }
        };
        self.change(None, |st| {
            record_user(&mut st.saved, &user, &scopes);
            (self.save)(st.saved.clone());
            st.account = Account::Connected { user, scopes };
        });
        self.cancel_left_open().await;
        self.open_stream();
    }

    /// Validates the token, refreshing it once if Twitch says it has expired.
    async fn validated(&self) -> Result<Validated, AuthError> {
        let access = self.tokens.access().await.ok_or(AuthError::SignedOut)?;
        if let Some(validated) = validate(self.deps.http.as_ref(), &access).await? {
            return Ok(validated);
        }
        self.tokens.refresh(&access).await?;
        let access = self.tokens.access().await.ok_or(AuthError::SignedOut)?;
        validate(self.deps.http.as_ref(), &access)
            .await?
            .ok_or(AuthError::SignedOut)
    }

    /// Twitch can't be reached at start: show the account saved last time, with no stream.
    fn fall_back_to_saved(&self) {
        self.change(None, |st| {
            st.account = match &st.saved.user_id {
                Some(id) => Account::Connected {
                    user: TwitchUser {
                        id: id.clone(),
                        login: st.saved.login.clone(),
                        display_name: st.saved.display_name.clone(),
                        broadcaster_type: st.saved.broadcaster_type.clone(),
                    },
                    scopes: st.saved.scopes.clone(),
                },
                None => Account::Disconnected,
            };
            st.retry_login = matches!(st.account, Account::Connected { .. });
        });
    }

    /// Cancels a prediction pallago left open before the last quit, if Twitch still shows it open.
    async fn cancel_left_open(&self) {
        let Some(user) = self.user() else {
            return;
        };
        let left = self.state.lock().unwrap().saved.open_prediction.clone();
        let Some(id) = left else {
            return;
        };
        // Forgotten only once Twitch shows it over: a failed read or cancel keeps the id for a retry.
        let over = match self.helix.prediction(&user.id, Some(&id)).await {
            Ok(None) => true,
            Ok(Some(prediction)) => match prediction.status {
                PredictionStatus::Active | PredictionStatus::Locked => {
                    self.helix.end_prediction(&user.id, &id, None).await.is_ok()
                }
                PredictionStatus::Resolved | PredictionStatus::Canceled => true,
            },
            Err(_) => false,
        };
        if over && self.engine.lock().unwrap().open_id().as_deref() != Some(id.as_str()) {
            self.change(None, |st| {
                st.saved.open_prediction = None;
                (self.save)(st.saved.clone());
            });
        }
    }

    /// Waits until the engine holds no prediction, one being opened at Twitch included. The caller
    /// bounds the wait.
    async fn settle(self: &Arc<Self>) {
        loop {
            let now = self.now_ms();
            if self.engine.lock().unwrap().now_view(now).is_none() {
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
    }

    /// Every 30 s: a saved account shown without Twitch is checked again, and a prediction left
    /// open is cancelled once the account is connected and the engine has none.
    async fn retry(self: &Arc<Self>) {
        let (retry, waiting, connected, left) = {
            let st = self.state.lock().unwrap();
            (
                st.retry_login,
                matches!(st.account, Account::Waiting { .. }),
                matches!(st.account, Account::Connected { .. }),
                st.saved.open_prediction.is_some(),
            )
        };
        if retry && !waiting {
            self.check_login().await;
        } else if connected && left && self.engine.lock().unwrap().open_id().is_none() {
            self.cancel_left_open().await;
        }
    }

    /// Opens the event stream for a connected account that may run predictions.
    fn open_stream(self: &Arc<Self>) {
        let mut st = self.state.lock().unwrap();
        if st.stream.is_some() {
            return;
        }
        let user_id = match &st.account {
            Account::Connected { user, scopes }
                if can_predict(user) && missing_scopes(scopes).is_empty() =>
            {
                user.id.clone()
            }
            _ => return,
        };
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let helix = self.helix.clone();
        let subscribe: SubscribeFn = Arc::new(
            move |session: String,
                  subscription: Subscription|
                  -> BoxFuture<'static, Result<(), ApiError>> {
                let helix = helix.clone();
                Box::pin(async move { helix.subscribe(&session, &subscription).await })
            },
        );
        st.stream = Some(EventStream::start(
            self.deps.connector.clone(),
            self.deps.eventsub_url.clone(),
            prediction_subscriptions(&user_id),
            subscribe,
            tx,
        ));
        drop(st);
        let reader = self.clone();
        self.track(tokio::spawn(async move {
            let mut rx = rx;
            while let Some(event) = rx.recv().await {
                reader.on_stream(event, &user_id).await;
            }
        }));
    }

    async fn on_stream(self: &Arc<Self>, event: StreamEvent, user_id: &str) {
        match event {
            StreamEvent::Ready { .. } => {
                self.feed(Input::Twitch(TwitchInput::Ready(true)));
                if let Ok(current) = self.helix.prediction(user_id, None).await {
                    self.feed(Input::Twitch(TwitchInput::Current(
                        current.map(|p| (p.id, p.status)),
                    )));
                }
                let open = self.engine.lock().unwrap().open_id();
                if let Some(id) = open
                    && let Ok(Some(p)) = self.helix.prediction(user_id, Some(&id)).await
                {
                    self.feed(Input::Twitch(TwitchInput::Current(Some((p.id, p.status)))));
                }
            }
            StreamEvent::Down => self.feed(Input::Twitch(TwitchInput::Ready(false))),
            StreamEvent::Notice(TwitchNotice::PredictionBegan { id }) => {
                self.feed(Input::Twitch(TwitchInput::Began { id }));
            }
            StreamEvent::Notice(TwitchNotice::PredictionLocked { id }) => {
                self.feed(Input::Twitch(TwitchInput::Locked { id }));
            }
            StreamEvent::Notice(TwitchNotice::PredictionEnded { id, resolved }) => {
                self.feed(Input::Twitch(TwitchInput::Ended { id, resolved }));
            }
            StreamEvent::Revoked { status }
                if status == "authorization_revoked" || status == "user_removed" =>
            {
                self.sign_out().await;
            }
            StreamEvent::Revoked { .. } => {}
            StreamEvent::SignedOut => self.sign_out().await,
        }
    }

    /// Stops the stream, forgets the token and shows the account as signed out.
    async fn sign_out(self: &Arc<Self>) {
        self.stop_stream();
        let _ = self.tokens.forget().await;
        self.change(None, |st| {
            st.account = Account::SignedOut;
            st.account_error = Some(SIGNED_OUT.to_string());
            st.retry_login = false;
            forget_user(&mut st.saved);
            (self.save)(st.saved.clone());
        });
        self.feed(Input::Twitch(TwitchInput::Ready(false)));
    }

    /// Hourly: a token Twitch no longer accepts is refreshed, or the account is signed out.
    async fn validate_now(self: &Arc<Self>) {
        if !self.is_connected() {
            return;
        }
        let Some(access) = self.tokens.access().await else {
            return;
        };
        if let Ok(None) = validate(self.deps.http.as_ref(), &access).await
            && let Err(AuthError::SignedOut) = self.tokens.refresh(&access).await
        {
            self.sign_out().await;
        }
    }

    fn spawn_login(self: &Arc<Self>, mine: u64, start: DeviceStart) {
        let deadline = Instant::now() + Duration::from_secs(start.expires_in);
        let every = Duration::from_secs(start.interval.max(1));
        let task = tokio::spawn(
            self.clone()
                .poll_login(mine, start.device_code, every, deadline),
        );
        self.track(task);
    }

    /// Polls until the streamer approves, the code expires, or the login is cancelled.
    async fn poll_login(
        self: Arc<Self>,
        mine: u64,
        device_code: String,
        every: Duration,
        deadline: Instant,
    ) {
        loop {
            sleep(every).await;
            if self.generation() != mine {
                return;
            }
            let outcome = if Instant::now() >= deadline {
                Ok(DevicePoll::Expired)
            } else {
                poll_device(self.deps.http.as_ref(), &self.deps.client_id, &device_code).await
            };
            match outcome {
                Ok(DevicePoll::Pending)
                | Err(AuthError::Offline | AuthError::SignedOut | AuthError::Keychain(_)) => {}
                Ok(DevicePoll::Expired) => {
                    self.change(Some(mine), |st| {
                        st.account = Account::Disconnected;
                        st.account_error = Some(EXPIRED.to_string());
                    });
                    return;
                }
                Err(AuthError::Refused(message)) => {
                    self.change(Some(mine), |st| {
                        st.account = Account::Disconnected;
                        st.account_error = Some(message);
                    });
                    return;
                }
                Ok(DevicePoll::Approved(tokens, scopes)) => {
                    self.finish_login(mine, tokens, scopes).await;
                    return;
                }
            }
        }
    }

    /// After approval: keeps the pair in the keychain, reads the account and opens the stream.
    async fn finish_login(self: &Arc<Self>, mine: u64, tokens: Tokens, scopes: Vec<String>) {
        match self.tokens.save(tokens).await {
            Ok(()) => {}
            Err(KeychainError::Unavailable) => {
                self.change(Some(mine), |st| {
                    st.account = Account::KeychainUnavailable;
                    st.account_error = Some(KEYCHAIN_DOWN.to_string());
                });
                return;
            }
            Err(KeychainError::Failed) => {
                self.change(Some(mine), |st| {
                    st.account = Account::Disconnected;
                    st.account_error = Some(SAVE_FAILED.to_string());
                });
                return;
            }
        }
        let user = match self.helix.user().await {
            Ok(user) => user,
            Err(_) => {
                let _ = self.tokens.revoke_and_forget().await;
                self.change(Some(mine), |st| {
                    st.account = Account::Disconnected;
                    st.account_error = Some(NO_ACCOUNT.to_string());
                });
                return;
            }
        };
        let applied = self.change(Some(mine), |st| {
            record_user(&mut st.saved, &user, &scopes);
            (self.save)(st.saved.clone());
            st.account = Account::Connected { user, scopes };
        });
        if applied {
            self.cancel_left_open().await;
            self.open_stream();
        } else {
            // A cancel came while the login was being read: the pair must not stay behind.
            let _ = self.tokens.revoke_and_forget().await;
        }
    }
}

/// Runs the commands in order, each against Twitch, then feeds the answer back.
async fn execute_all(svc: Arc<Svc>, commands: Vec<Command>) {
    for command in commands {
        execute(&svc, command).await;
    }
}

async fn execute(svc: &Arc<Svc>, command: Command) {
    match command {
        Command::Create {
            title,
            outcomes,
            window_seconds,
            ..
        } => {
            let Some(user) = svc.user() else {
                svc.feed(Input::Twitch(TwitchInput::CreateFailed {
                    busy: false,
                    message: NOT_CONNECTED.to_string(),
                }));
                return;
            };
            let input = match svc
                .helix
                .create_prediction(&user.id, &title, &outcomes, window_seconds)
                .await
            {
                Ok(prediction) => TwitchInput::Created {
                    id: prediction.id,
                    outcome_ids: prediction.outcome_ids,
                },
                Err(error) => {
                    if matches!(error, ApiError::SignedOut) {
                        svc.sign_out().await;
                    }
                    TwitchInput::CreateFailed {
                        busy: error.is_busy(),
                        message: refusal(&error),
                    }
                }
            };
            svc.feed(Input::Twitch(input));
        }
        Command::Resolve { id, outcome_id } => end(svc, id, Some(outcome_id)).await,
        Command::Cancel { id } => end(svc, id, None).await,
    }
}

/// Resolves (with the winning outcome) or cancels one of pallago's predictions.
async fn end(svc: &Arc<Svc>, id: String, winner: Option<String>) {
    let Some(user) = svc.user() else {
        svc.feed(Input::Twitch(TwitchInput::EndFailed {
            id,
            signed_out: true,
        }));
        return;
    };
    let input = match svc
        .helix
        .end_prediction(&user.id, &id, winner.as_deref())
        .await
    {
        Ok(()) => TwitchInput::EndDone { id },
        Err(error) => {
            let signed_out = matches!(error, ApiError::SignedOut);
            if signed_out {
                svc.sign_out().await;
            }
            TwitchInput::EndFailed { id, signed_out }
        }
    };
    svc.feed(Input::Twitch(input));
}

/// The message for a refused Create or End, in plain words. Never a token.
fn refusal(error: &ApiError) -> String {
    match error {
        ApiError::Refused { message, .. } if message.is_empty() => REFUSED.to_string(),
        ApiError::Refused { message, .. } => message.clone(),
        ApiError::Offline => UNREACHABLE.to_string(),
        ApiError::SignedOut => NO_LONGER_ACCEPTS.to_string(),
    }
}

/// Stores `value` in `slot` and returns true when it differs from what was there.
fn replace_if_changed<T: Clone + PartialEq>(slot: &Mutex<Option<T>>, value: &T) -> bool {
    let mut last = slot.lock().unwrap();
    if last.as_ref() == Some(value) {
        return false;
    }
    *last = Some(value.clone());
    true
}

fn can_predict(user: &TwitchUser) -> bool {
    matches!(user.broadcaster_type.as_str(), "affiliate" | "partner")
}

fn record_user(saved: &mut TwitchSaved, user: &TwitchUser, scopes: &[String]) {
    saved.user_id = Some(user.id.clone());
    saved.login = user.login.clone();
    saved.display_name = user.display_name.clone();
    saved.broadcaster_type = user.broadcaster_type.clone();
    saved.scopes = scopes.to_vec();
}

fn forget_user(saved: &mut TwitchSaved) {
    saved.user_id = None;
    saved.login.clear();
    saved.display_name.clear();
    saved.broadcaster_type.clear();
    saved.scopes.clear();
}

fn account_view(account: &Account) -> TwitchAccount {
    match account {
        Account::NotSetUp => TwitchAccount::NotSetUp,
        Account::KeychainUnavailable => TwitchAccount::KeychainUnavailable,
        Account::Disconnected => TwitchAccount::Disconnected,
        Account::Waiting {
            user_code,
            verification_uri,
        } => TwitchAccount::Waiting {
            user_code: user_code.clone(),
            verification_uri: verification_uri.clone(),
        },
        Account::Connected { user, scopes } => TwitchAccount::Connected {
            login: user.login.clone(),
            display_name: user.display_name.clone(),
            can_predict: can_predict(user),
            needs_reconnect: !missing_scopes(scopes).is_empty(),
        },
        Account::SignedOut => TwitchAccount::SignedOut,
    }
}

/// Why no question can start for the account, or None when the account may predict.
fn blocked_by(account: &Account) -> Option<String> {
    let text = match account {
        Account::NotSetUp => NOT_SET_UP,
        Account::KeychainUnavailable
        | Account::Disconnected
        | Account::Waiting { .. }
        | Account::SignedOut => CONNECT_FIRST,
        Account::Connected { user, scopes } => {
            if !missing_scopes(scopes).is_empty() {
                RECONNECT
            } else if !can_predict(user) {
                AFFILIATE_ONLY
            } else {
                return None;
            }
        }
    };
    Some(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seams::{FetchError, no_notify};
    use crate::testing::{
        FakeConnector, FakeKeychain, FakeTransport, FakeTwitch, es_notification, es_revocation,
        es_welcome,
    };
    use crate::twitch_api::HELIX_BASE;
    use crate::twitch_auth::{KEYCHAIN_KEY, OAUTH_BASE};
    use serde_json::{Value, json};

    fn device_url() -> String {
        format!("{OAUTH_BASE}/device")
    }
    fn token_url() -> String {
        format!("{OAUTH_BASE}/token")
    }
    fn validate_url() -> String {
        format!("{OAUTH_BASE}/validate")
    }
    fn revoke_url() -> String {
        format!("{OAUTH_BASE}/revoke")
    }
    fn users_url() -> String {
        format!("{HELIX_BASE}/users")
    }
    fn predictions_url() -> String {
        format!("{HELIX_BASE}/predictions")
    }
    fn subscriptions_url() -> String {
        format!("{HELIX_BASE}/eventsub/subscriptions")
    }

    /// What a test needs to look at: the service, its saves and the connector.
    struct Rig {
        service: TwitchService,
        saves: Arc<Mutex<Vec<TwitchSaved>>>,
        connector: Arc<FakeConnector>,
    }

    fn rig(
        fake: &Arc<FakeTwitch>,
        keychain: &Arc<FakeKeychain>,
        transports: Vec<Arc<FakeTransport>>,
        saved: TwitchSaved,
    ) -> Rig {
        rig_with(fake, keychain, transports, saved, "test-client")
    }

    fn rig_with(
        fake: &Arc<FakeTwitch>,
        keychain: &Arc<FakeKeychain>,
        transports: Vec<Arc<FakeTransport>>,
        saved: TwitchSaved,
        client_id: &str,
    ) -> Rig {
        let saves = Arc::new(Mutex::new(Vec::new()));
        let sink = saves.clone();
        let save: SaveFn = Arc::new(move |snapshot| sink.lock().unwrap().push(snapshot));
        let connector = FakeConnector::new(transports, &[]);
        let deps = TwitchDeps {
            http: fake.clone(),
            keychain: keychain.clone(),
            connector: connector.clone(),
            client_id: client_id.to_string(),
            eventsub_url: "wss://eventsub.test/ws".to_string(),
        };
        Rig {
            service: TwitchService::new(deps, saved, save, no_notify()),
            saves,
            connector,
        }
    }

    fn room_link() -> RoomLink {
        RoomLink::Connected {
            room: "r".to_string(),
            own_slot: 1,
            others: vec![(2, "Mara".to_string())],
        }
    }

    /// A stored login, a validate that answers OK with the required scope, an affiliate user, an
    /// empty prediction list and an accepted subscription.
    fn connected(fake: &FakeTwitch, keychain: &FakeKeychain) {
        connected_as(fake, keychain, "affiliate", &["channel:manage:predictions"]);
    }

    /// `connected`, for a channel of `broadcaster_type` whose login granted `scopes`.
    fn connected_as(
        fake: &FakeTwitch,
        keychain: &FakeKeychain,
        broadcaster_type: &str,
        scopes: &[&str],
    ) {
        keychain
            .set(KEYCHAIN_KEY, r#"{"access":"acc-1","refresh":"ref-1"}"#)
            .unwrap();
        fake.reply(
            "GET",
            &validate_url(),
            200,
            json!({"client_id": "test-client", "login": "bridgeplays", "user_id": "100",
                "scopes": scopes, "expires_in": 3600}),
        );
        fake.reply(
            "GET",
            &users_url(),
            200,
            json!({"data": [{"id": "100", "login": "bridgeplays", "display_name": "BridgePlays",
                "broadcaster_type": broadcaster_type}]}),
        );
        fake.reply("GET", &predictions_url(), 200, json!({"data": []}));
        fake.reply("POST", &subscriptions_url(), 202, Value::Null);
    }

    fn welcome_transport() -> Arc<FakeTransport> {
        FakeTransport::new(&[&es_welcome("s1", 10)], false)
    }

    fn body_of(request: &crate::seams::HttpRequest) -> Value {
        serde_json::from_str(request.body.as_deref().unwrap_or("null")).unwrap()
    }

    /// The requests sent to `method url`, as parsed JSON bodies.
    fn bodies(fake: &FakeTwitch, method: &str, url: &str) -> Vec<Value> {
        fake.requests()
            .iter()
            .filter(|r| r.method == method && r.url.split('?').next() == Some(url))
            .map(body_of)
            .collect()
    }

    fn no_token_in(text: &str, device_code: &str) {
        assert!(!text.contains("acc-"), "token in {text}");
        assert!(!text.contains("ref-"), "token in {text}");
        assert!(!text.contains(device_code), "device code in {text}");
    }

    #[tokio::test(start_paused = true)]
    async fn empty_client_id_is_not_set_up_and_sends_nothing() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let rig = rig_with(&fake, &keychain, vec![], TwitchSaved::default(), "");
        rig.service.start().await;
        let view = rig.service.view();
        assert_eq!(view.account, TwitchAccount::NotSetUp);
        assert!(
            view.questions
                .iter()
                .all(|q| !q.can_start && q.why_not.as_deref() == Some(NOT_SET_UP))
        );
        assert!(fake.requests().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn keychain_unavailable_at_start_shows_the_keychain_error() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::unavailable();
        let rig = rig(&fake, &keychain, vec![], TwitchSaved::default());
        rig.service.start().await;
        let view = rig.service.view();
        assert_eq!(view.account, TwitchAccount::KeychainUnavailable);
        assert_eq!(view.account_error.as_deref(), Some(KEYCHAIN_DOWN));
    }

    #[tokio::test(start_paused = true)]
    async fn device_login_stores_the_pair_and_keeps_tokens_out_of_saves_and_views() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let transport = welcome_transport();
        let rig = rig(&fake, &keychain, vec![transport], TwitchSaved::default());
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-secret-code", "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"message": "authorization_pending"}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"message": "authorization_pending"}),
        );
        fake.reply(
            "POST",
            &token_url(),
            200,
            json!({"access_token": "acc-1", "refresh_token": "ref-1",
                "scope": ["channel:manage:predictions"]}),
        );
        fake.reply(
            "GET",
            &users_url(),
            200,
            json!({"data": [{"id": "100", "login": "bridgeplays", "display_name": "BridgePlays",
                "broadcaster_type": "affiliate"}]}),
        );
        fake.reply("GET", &predictions_url(), 200, json!({"data": []}));
        fake.reply("POST", &subscriptions_url(), 202, Value::Null);

        rig.service.start().await;
        rig.service.connect().await;
        sleep_secs(1).await;
        let waiting = rig.service.view();
        assert_eq!(
            waiting.account,
            TwitchAccount::Waiting {
                user_code: "ABCD-EFGH".to_string(),
                verification_uri: "https://www.twitch.tv/activate".to_string(),
            }
        );
        let mut views = vec![waiting];

        sleep_secs(16).await;
        views.push(rig.service.view());
        assert_eq!(
            keychain.stored(KEYCHAIN_KEY).as_deref(),
            Some(r#"{"access":"acc-1","refresh":"ref-1"}"#)
        );
        let view = rig.service.view();
        assert_eq!(
            view.account,
            TwitchAccount::Connected {
                login: "bridgeplays".to_string(),
                display_name: "BridgePlays".to_string(),
                can_predict: true,
                needs_reconnect: false,
            }
        );
        let last = rig.saves.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last.login, "bridgeplays");
        assert_eq!(last.scopes, vec!["channel:manage:predictions".to_string()]);
        assert_eq!(fake.count("POST", &subscriptions_url()), 3);
        let saved_text = format!("{last:?}");
        no_token_in(&saved_text, "dev-secret-code");
        for view in views.iter().chain(std::iter::once(&view)) {
            let json = serde_json::to_string(view).unwrap();
            no_token_in(&json, "dev-secret-code");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_connect_stops_the_polling() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let rig = rig(&fake, &keychain, vec![], TwitchSaved::default());
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-1", "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"message": "authorization_pending"}),
        );
        rig.service.start().await;
        rig.service.connect().await;
        sleep_secs(6).await;
        rig.service.cancel_connect().await;
        let polls = fake.count("POST", &token_url());
        sleep_secs(60).await;
        assert_eq!(fake.count("POST", &token_url()), polls);
        assert_eq!(rig.service.view().account, TwitchAccount::Disconnected);
    }

    #[tokio::test(start_paused = true)]
    async fn an_expired_code_disconnects_with_the_expiry_sentence() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let rig = rig(&fake, &keychain, vec![], TwitchSaved::default());
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-1", "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 12, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"message": "authorization_pending"}),
        );
        rig.service.start().await;
        rig.service.connect().await;
        sleep_secs(20).await;
        let view = rig.service.view();
        assert_eq!(view.account, TwitchAccount::Disconnected);
        assert_eq!(view.account_error.as_deref(), Some(EXPIRED));
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_keychain_save_after_approval_disconnects() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain.set_fail(true);
        let rig = rig(&fake, &keychain, vec![], TwitchSaved::default());
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-1", "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            200,
            json!({"access_token": "acc-1", "refresh_token": "ref-1", "scope": []}),
        );
        rig.service.start().await;
        rig.service.connect().await;
        sleep_secs(6).await;
        let view = rig.service.view();
        assert_eq!(view.account, TwitchAccount::Disconnected);
        assert_eq!(view.account_error.as_deref(), Some(SAVE_FAILED));
    }

    #[tokio::test(start_paused = true)]
    async fn an_unavailable_keychain_on_connect_shows_the_keychain_state() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::unavailable();
        let rig = rig(&fake, &keychain, vec![], TwitchSaved::default());
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-1", "user_code": "ABCD-EFGH",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            200,
            json!({"access_token": "acc-1", "refresh_token": "ref-1", "scope": []}),
        );
        rig.service.start().await;
        rig.service.connect().await;
        sleep_secs(6).await;
        let view = rig.service.view();
        assert_eq!(view.account, TwitchAccount::KeychainUnavailable);
        assert_eq!(view.account_error.as_deref(), Some(KEYCHAIN_DOWN));
    }

    #[tokio::test(start_paused = true)]
    async fn a_non_affiliate_is_connected_but_cannot_predict_and_never_connects_eventsub() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        connected_as(&fake, &keychain, "", &["channel:manage:predictions"]);
        let rig = rig(
            &fake,
            &keychain,
            vec![welcome_transport()],
            TwitchSaved::default(),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        let view = rig.service.view();
        assert!(matches!(
            view.account,
            TwitchAccount::Connected {
                can_predict: false,
                ..
            }
        ));
        assert!(
            view.questions
                .iter()
                .all(|q| q.why_not.as_deref() == Some(AFFILIATE_ONLY))
        );
        assert!(rig.connector.urls().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_scope_asks_to_reconnect_and_opens_no_stream() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        connected_as(&fake, &keychain, "affiliate", &[]);
        let rig = rig(
            &fake,
            &keychain,
            vec![welcome_transport()],
            TwitchSaved::default(),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        let view = rig.service.view();
        assert!(matches!(
            view.account,
            TwitchAccount::Connected {
                needs_reconnect: true,
                ..
            }
        ));
        assert!(
            view.questions
                .iter()
                .all(|q| q.why_not.as_deref() == Some(RECONNECT))
        );
        assert!(rig.connector.urls().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn start_cancels_a_prediction_left_open_and_clears_the_record() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        // The by-id read answers first; the Ready-time read after it gets the empty list.
        fake.reply(
            "GET",
            &predictions_url(),
            200,
            json!({"data": [{"id": "old", "status": "ACTIVE", "outcomes": []}]}),
        );
        connected(&fake, &keychain);
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        let saved = TwitchSaved {
            open_prediction: Some("old".to_string()),
            ..TwitchSaved::default()
        };
        let rig = rig(&fake, &keychain, vec![welcome_transport()], saved);
        rig.service.start().await;
        sleep_secs(2).await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["id"], "old");
        assert_eq!(patches[0]["status"], "CANCELED");
        assert_eq!(
            rig.saves.lock().unwrap().last().unwrap().open_prediction,
            None
        );
    }

    #[tokio::test(start_paused = true)]
    async fn start_does_not_cancel_a_prediction_twitch_has_resolved() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        fake.reply(
            "GET",
            &predictions_url(),
            200,
            json!({"data": [{"id": "old", "status": "RESOLVED", "outcomes": []}]}),
        );
        connected(&fake, &keychain);
        let saved = TwitchSaved {
            open_prediction: Some("old".to_string()),
            ..TwitchSaved::default()
        };
        let rig = rig(&fake, &keychain, vec![welcome_transport()], saved);
        rig.service.start().await;
        sleep_secs(2).await;
        assert_eq!(fake.count("PATCH", &predictions_url()), 0);
        assert_eq!(
            rig.saves.lock().unwrap().last().unwrap().open_prediction,
            None
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_prediction_left_open_by_a_lost_login_is_cancelled_after_reconnecting() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        // `connected` queues the empty list for the Ready-time read at start. Then: the by-id read
        // on reconnect finds p1 still ACTIVE, and the Ready-time read after it gets the empty list.
        connected(&fake, &keychain);
        fake.reply(
            "GET",
            &predictions_url(),
            200,
            json!({"data": [{"id": "p1", "status": "ACTIVE", "outcomes": []}]}),
        );
        fake.reply("GET", &predictions_url(), 200, json!({"data": []}));
        // The Resolve's 401 refreshes the token, which Twitch refuses; the device login that
        // follows is approved with new tokens. The PATCH after that reconnect succeeds.
        fake.reply(
            "POST",
            &device_url(),
            200,
            json!({"device_code": "dev-code", "user_code": "WXYZ-1234",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800, "interval": 5}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"status": 400, "message": "Invalid refresh token"}),
        );
        fake.reply(
            "POST",
            &token_url(),
            200,
            json!({"access_token": "acc-2", "refresh_token": "ref-2",
                "scope": ["channel:manage:predictions"]}),
        );
        fake.reply(
            "PATCH",
            &predictions_url(),
            401,
            json!({"error": "Unauthorized", "status": 401, "message": "invalid access token"}),
        );
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        outcomes_reply(&fake);

        let transport = welcome_transport();
        let rig = rig(
            &fake,
            &keychain,
            vec![transport.clone(), welcome_transport()],
            TwitchSaved::default(),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        rig.service.room(vec![], room_link(), StuckReading::Full);
        sleep_secs(1).await;
        rig.service
            .start_question(TwitchQuestion::KeyItemSoon)
            .await;
        sleep_secs(1).await;
        transport.push(&es_notification(
            "channel.prediction.begin",
            json!({"id": "p1"}),
        ));
        sleep_secs(1).await;
        transport.push(&es_notification(
            "channel.prediction.lock",
            json!({"id": "p1"}),
        ));
        sleep_secs(1).await;
        rig.service.room(
            vec![RoomEvent::Received {
                kind: crate::api::ItemKind::Progression,
                sender: 2,
                replayed: false,
            }],
            room_link(),
            StuckReading::Full,
        );
        sleep_secs(3).await;
        assert_eq!(fake.count("PATCH", &predictions_url()), 1);
        assert_eq!(rig.service.view().account, TwitchAccount::SignedOut);
        assert_eq!(
            rig.saves
                .lock()
                .unwrap()
                .last()
                .unwrap()
                .open_prediction
                .as_deref(),
            Some("p1")
        );

        rig.service.connect().await;
        sleep_secs(8).await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 2);
        assert_eq!(patches[1]["status"], "CANCELED");
        assert_eq!(patches[1]["id"], "p1");
        assert_eq!(
            rig.saves.lock().unwrap().last().unwrap().open_prediction,
            None
        );
    }

    /// Starts a connected service with a running stream, ready for predictions.
    async fn ready_service(
        fake: &Arc<FakeTwitch>,
        keychain: &Arc<FakeKeychain>,
    ) -> (Rig, Arc<FakeTransport>) {
        connected(fake, keychain);
        let transport = welcome_transport();
        let rig = rig(
            fake,
            keychain,
            vec![transport.clone()],
            TwitchSaved::default(),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        rig.service.room(vec![], room_link(), StuckReading::Full);
        sleep_secs(1).await;
        (rig, transport)
    }

    fn outcomes_reply(fake: &FakeTwitch) {
        fake.reply(
            "POST",
            &predictions_url(),
            200,
            json!({"data": [{"id": "p1", "status": "ACTIVE",
                "outcomes": [{"id": "o1", "title": "Yes"}, {"id": "o2", "title": "No"}]}]}),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_run_resolves_the_prediction_and_records_the_result() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        outcomes_reply(&fake);
        let (rig, transport) = ready_service(&fake, &keychain).await;

        rig.service
            .start_question(TwitchQuestion::KeyItemSoon)
            .await;
        sleep_secs(1).await;
        assert_eq!(fake.count("POST", &predictions_url()), 1);
        transport.push(&es_notification(
            "channel.prediction.begin",
            json!({"id": "p1"}),
        ));
        sleep_secs(1).await;
        transport.push(&es_notification(
            "channel.prediction.lock",
            json!({"id": "p1"}),
        ));
        sleep_secs(1).await;
        rig.service.room(
            vec![RoomEvent::Received {
                kind: crate::api::ItemKind::Progression,
                sender: 2,
                replayed: false,
            }],
            room_link(),
            StuckReading::Full,
        );
        sleep_secs(1).await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["status"], "RESOLVED");
        assert_eq!(patches[0]["winning_outcome_id"], "o1");

        transport.push(&es_notification(
            "channel.prediction.end",
            json!({"id": "p1", "status": "resolved"}),
        ));
        sleep_secs(1).await;
        let view = rig.service.view();
        assert_eq!(view.recent[0].result, "Yes");
        assert!(view.now.is_none());
        let saves = rig.saves.lock().unwrap();
        assert!(
            saves
                .iter()
                .any(|s| s.open_prediction.as_deref() == Some("p1"))
        );
        assert_eq!(saves.last().unwrap().open_prediction, None);
        let json = serde_json::to_string(&view).unwrap();
        no_token_in(&json, "dev-secret-code");
        no_token_in(&format!("{:?}", saves.last().unwrap()), "dev-secret-code");
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_cancels_the_open_prediction_then_revokes_the_token() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        fake.reply("POST", &revoke_url(), 200, Value::Null);
        outcomes_reply(&fake);
        let (rig, _transport) = ready_service(&fake, &keychain).await;
        rig.service
            .start_question(TwitchQuestion::KeyItemSoon)
            .await;
        sleep_secs(1).await;

        rig.service.disconnect().await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["status"], "CANCELED");
        let requests = fake.requests();
        let patch_at = requests.iter().position(|r| r.method == "PATCH").unwrap();
        let revoke_at = requests
            .iter()
            .position(|r| r.url.starts_with(&revoke_url()))
            .unwrap();
        assert!(patch_at < revoke_at);
        assert_eq!(keychain.stored(KEYCHAIN_KEY), None);
        assert_eq!(rig.service.view().account, TwitchAccount::Disconnected);
    }

    #[tokio::test(start_paused = true)]
    async fn shutdown_with_an_open_prediction_cancels_it() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        outcomes_reply(&fake);
        let (rig, _transport) = ready_service(&fake, &keychain).await;
        rig.service
            .start_question(TwitchQuestion::KeyItemSoon)
            .await;
        sleep_secs(1).await;

        rig.service.shutdown().await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["status"], "CANCELED");
    }

    #[tokio::test(start_paused = true)]
    async fn a_revoked_authorization_signs_out_and_forgets_the_token() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        let (rig, transport) = ready_service(&fake, &keychain).await;
        transport.push(&es_revocation(
            "channel.prediction.begin",
            "authorization_revoked",
        ));
        sleep_secs(1).await;
        assert_eq!(rig.service.view().account, TwitchAccount::SignedOut);
        assert_eq!(keychain.stored(KEYCHAIN_KEY), None);
    }

    #[tokio::test(start_paused = true)]
    async fn the_hourly_check_signs_out_a_login_twitch_no_longer_accepts() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        connected(&fake, &keychain);
        // The start-up validate gets the OK above; every later one gets a 401.
        fake.reply(
            "GET",
            &validate_url(),
            401,
            json!({"status": 401, "message": "invalid access token"}),
        );
        fake.reply(
            "POST",
            &token_url(),
            400,
            json!({"status": 400, "message": "invalid refresh token"}),
        );
        let rig = rig(
            &fake,
            &keychain,
            vec![welcome_transport()],
            TwitchSaved::default(),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        assert_eq!(fake.count("GET", &validate_url()), 1);
        sleep_secs(3600).await;
        assert_eq!(fake.count("GET", &validate_url()), 2);
        assert_eq!(rig.service.view().account, TwitchAccount::SignedOut);
    }

    fn saved_open(rig: &Rig) -> Option<String> {
        rig.service
            .inner
            .state
            .lock()
            .unwrap()
            .saved
            .open_prediction
            .clone()
    }

    /// A saved login for the affiliate account, with `open` left open at Twitch.
    fn saved_login_with_open(open: &str) -> TwitchSaved {
        TwitchSaved {
            user_id: Some("100".to_string()),
            login: "bridgeplays".to_string(),
            display_name: "BridgePlays".to_string(),
            broadcaster_type: "affiliate".to_string(),
            scopes: vec!["channel:manage:predictions".to_string()],
            open_prediction: Some(open.to_string()),
            ..TwitchSaved::default()
        }
    }

    fn validate_ok(fake: &FakeTwitch) {
        fake.reply(
            "GET",
            &validate_url(),
            200,
            json!({"client_id": "test-client", "login": "bridgeplays", "user_id": "100",
                "scopes": ["channel:manage:predictions"], "expires_in": 3600}),
        );
    }

    fn affiliate_user_ok(fake: &FakeTwitch) {
        fake.reply(
            "GET",
            &users_url(),
            200,
            json!({"data": [{"id": "100", "login": "bridgeplays", "display_name": "BridgePlays",
                "broadcaster_type": "affiliate"}]}),
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_left_open_prediction_is_kept_while_twitch_is_offline_at_start() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain
            .set(KEYCHAIN_KEY, r#"{"access":"acc-1","refresh":"ref-1"}"#)
            .unwrap();
        fake.fail("GET", &validate_url(), FetchError::Offline);
        let rig = rig(&fake, &keychain, vec![], saved_login_with_open("p9"));
        rig.service.start().await;
        sleep_secs(5).await;
        assert_eq!(saved_open(&rig), Some("p9".to_string()));
        assert_eq!(fake.count("PATCH", &predictions_url()), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fallback_login_retries_and_cancels_the_left_open_prediction_once_twitch_is_back() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain
            .set(KEYCHAIN_KEY, r#"{"access":"acc-1","refresh":"ref-1"}"#)
            .unwrap();
        // The start-up validate fails offline; the retry 30 s later gets the replies below.
        fake.fail("GET", &validate_url(), FetchError::Offline);
        validate_ok(&fake);
        affiliate_user_ok(&fake);
        // The by-id read finds p9 still open; the Ready-time read after the stream opens gets none.
        fake.reply(
            "GET",
            &predictions_url(),
            200,
            json!({"data": [{"id": "p9", "status": "ACTIVE", "outcomes": []}]}),
        );
        fake.reply("GET", &predictions_url(), 200, json!({"data": []}));
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        fake.reply("POST", &subscriptions_url(), 202, Value::Null);
        let rig = rig(
            &fake,
            &keychain,
            vec![welcome_transport()],
            saved_login_with_open("p9"),
        );
        rig.service.start().await;
        sleep_secs(31).await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["id"], "p9");
        assert_eq!(patches[0]["status"], "CANCELED");
        assert_eq!(saved_open(&rig), None);
        assert!(!rig.connector.urls().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_read_of_the_left_open_prediction_keeps_the_record() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain
            .set(KEYCHAIN_KEY, r#"{"access":"acc-1","refresh":"ref-1"}"#)
            .unwrap();
        validate_ok(&fake);
        affiliate_user_ok(&fake);
        fake.reply(
            "GET",
            &predictions_url(),
            500,
            json!({"status": 500, "message": "down"}),
        );
        fake.reply("POST", &subscriptions_url(), 202, Value::Null);
        let rig = rig(
            &fake,
            &keychain,
            vec![welcome_transport()],
            saved_login_with_open("p9"),
        );
        rig.service.start().await;
        sleep_secs(2).await;
        assert_eq!(fake.count("PATCH", &predictions_url()), 0);
        assert_eq!(saved_open(&rig), Some("p9".to_string()));
    }

    #[tokio::test(start_paused = true)]
    async fn quitting_while_a_create_is_in_flight_cancels_the_prediction_it_opens() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        outcomes_reply(&fake);
        fake.delay("POST", &predictions_url(), Duration::from_secs(1));
        let (rig, _transport) = ready_service(&fake, &keychain).await;
        rig.service
            .start_question(TwitchQuestion::KeyItemSoon)
            .await;
        // Let the create reach Twitch and wait for its answer.
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.service.shutdown().await;
        let patches = bodies(&fake, "PATCH", &predictions_url());
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0]["id"], "p1");
        assert_eq!(patches[0]["status"], "CANCELED");
    }

    #[tokio::test(start_paused = true)]
    async fn quitting_does_not_let_an_auto_start_open_another_prediction() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        connected(&fake, &keychain);
        outcomes_reply(&fake);
        // Cancelling the auto-started prediction takes a second, so the engine is free only later.
        fake.reply("PATCH", &predictions_url(), 200, json!({"data": []}));
        fake.delay("PATCH", &predictions_url(), Duration::from_secs(1));
        let saved = TwitchSaved {
            auto: BTreeSet::from([TwitchQuestion::KeyItemSoon]),
            predictions: PredictionSettings {
                gap_seconds: 0,
                ..PredictionSettings::default()
            },
            ..TwitchSaved::default()
        };
        let rig = rig(&fake, &keychain, vec![welcome_transport()], saved);
        rig.service.start().await;
        sleep_secs(2).await;
        rig.service.room(vec![], room_link(), StuckReading::Full);
        sleep_secs(2).await;
        assert_eq!(fake.count("POST", &predictions_url()), 1);
        rig.service.shutdown().await;
        let posts = fake.count("POST", &predictions_url());
        sleep_secs(10).await;
        assert_eq!(fake.count("POST", &predictions_url()), posts);
        assert_eq!(bodies(&fake, "PATCH", &predictions_url()).len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn disconnecting_a_fallback_login_is_not_undone_by_the_retry() {
        let fake = FakeTwitch::new();
        let keychain = FakeKeychain::new();
        keychain
            .set(KEYCHAIN_KEY, r#"{"access":"acc-1","refresh":"ref-1"}"#)
            .unwrap();
        fake.fail("GET", &validate_url(), FetchError::Offline);
        fake.reply("POST", &revoke_url(), 200, Value::Null);
        let rig = rig(&fake, &keychain, vec![], saved_login_with_open("p9"));
        rig.service.start().await;
        sleep_secs(1).await;
        rig.service.disconnect().await;
        sleep_secs(31).await;
        assert_eq!(rig.service.view().account, TwitchAccount::Disconnected);
        assert_eq!(rig.service.view().account_error, None);
    }

    async fn sleep_secs(seconds: u64) {
        sleep(Duration::from_secs(seconds)).await;
    }
}
