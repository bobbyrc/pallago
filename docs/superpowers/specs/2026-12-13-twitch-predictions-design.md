# Twitch connection and auto-settling predictions

Status: draft for approval, 2026-12-13.

## Intent

Archipelago streamers want their viewers involved in the run. Twitch predictions are Twitch's
built-in betting polls: the streamer asks a question, viewers bet channel points (free loyalty
points) on an answer, and someone settles it. Today a moderator has to open and settle each one by
hand, so almost nobody runs predictions about what happens inside a multiworld.

Pallago already knows what happens in the room. This project lets a streamer connect their Twitch
account to Pallago once; Pallago then opens predictions about the run and settles them itself from
room events. It only watches the game, so it is safe in any room, solo or shared.

It is also the foundation for the next project (viewers' channel-point redemptions that change a
solo run), which needs the same login and Twitch's live event stream.

The owner does not stream. The audience is Archipelago streamers in general.

## Goals

- Connect and disconnect a Twitch account from inside Pallago, with no secret shipped in the app
  and nothing for the streamer to paste.
- Five ready-made short questions that Pallago opens, locks, and settles or cancels correctly.
- One-click start for any question that fits the room right now.
- Optional auto-start per question type, so a streamer can leave it running hands-free.
- A Twitch layer (login, token care, requests, live event stream) that the next project can add
  to without rework.

## Non-goals

- YouTube or any other platform.
- Long questions ("Do I finish this session?", "Who finishes first?"). Twitch allows one
  prediction at a time, so a long one would block the short ones. They can be added later as new
  question types.
- Questions the streamer writes themselves.
- Channel-point redemptions, bits, polls, chat commands, a chat bot. Those are the next project.
- A new overlay widget. Twitch already shows a running prediction to viewers.
- Checking whether the stream is live before opening a prediction.

## Anti-goals

These would make the feature a failure even if it works:

- Settling a prediction wrongly. If Pallago is not certain of the outcome, it cancels, which
  refunds everyone. A refund is always acceptable; a wrong payout is not.
- Touching a prediction Pallago did not start.
- A token appearing in a log, in the settings file, in a screenshot, or in anything sent to the
  screens.
- A prediction left open forever because Pallago quit or lost the room.

## Constraints

Read from Twitch's documentation on 2026-12-13:

- A broadcaster may run only one prediction at a time.
- Question title: at most 45 characters. Outcomes: 2 to 10, each at most 25 characters.
- Betting window: 1 to 1800 seconds. Twitch locks betting itself when the window ends.
- Create is `POST https://api.twitch.tv/helix/predictions`; lock, resolve and cancel are
  `PATCH` on the same URL with status `LOCKED`, `RESOLVED` (needs `winning_outcome_id`) or
  `CANCELED`. Both need a user token with the `channel:manage:predictions` scope, and
  `broadcaster_id` must be the token's own user.
- An app that cannot keep a secret (a desktop app) may use only the device code flow or PKCE.
- Device code flow: `POST https://id.twitch.tv/oauth2/device` with `client_id` and `scopes`
  returns `device_code`, `user_code`, `verification_uri`, `expires_in` (1800) and `interval` (5).
  Pallago then polls `POST https://id.twitch.tv/oauth2/token` with grant type
  `urn:ietf:params:oauth:grant-type:device_code` and gets `authorization_pending` until the user
  approves. Refresh tokens from this flow are single-use and expire after 30 days without use.
- An app that keeps a login must call Twitch's `/validate` endpoint at start and every hour, and
  drop the login when the token is no longer valid.
- Live event stream ("EventSub over WebSocket"): connect to `wss://eventsub.wss.twitch.tv/ws`.
  Twitch sends a welcome message with a session id; the app must create a subscription within 10
  seconds or is disconnected. A `session_reconnect` message gives a new URL and 30 seconds to
  move. At most 3 such connections per user token.

From memory, not confirmed today; the builder confirms each in Twitch's docs before relying on it:

- Channel points, and so predictions, exist only on Affiliate and Partner channels. `Get Users`
  returns `broadcaster_type` (`affiliate`, `partner` or empty).
- The prediction event names are `channel.prediction.begin`, `.progress`, `.lock` and `.end`,
  version 1, readable with `channel:manage:predictions`.

Project constraints:

- `pallago-core` stays free of UI code and covered by tests. Tests bind only 127.0.0.1, write only
  to temp dirs, never reach the real Twitch, and use tokio's paused clock for timers.
- The app already has `reqwest` (HTTPS) and `tokio-tungstenite` (WebSocket), and seams (traits
  with fakes) for sockets (`Connector`, `Transport`) and HTTP GET (`Fetch`).
- Settings are a plain JSON file. There is no secret storage yet.

## Approaches

- **A. Requests only.** HTTPS requests for everything, re-reading an open prediction every 15
  seconds or so to notice a moderator cancelling it. Smallest build. Recommended by the designer.
- **B. Requests plus the live event stream. Chosen by the owner.** Also hold a WebSocket to Twitch
  and be told of prediction changes at once. It costs a second connection to keep alive, but the
  next project needs that stream anyway, so it is built once, now.
- **C. Through a tool streamers already run (Streamer.bot).** Dropped: a second install and a
  second setup work against what Pallago is for.

## What the owner decided

- Twitch only.
- Predictions are started both ways: one click by the streamer, and optional auto-start per
  question type.
- The first version has the five short questions below and no long ones.
- Approach B.

Everything else in this document is the designer's proposal.

## Design

### The Twitch app registration

Twitch identifies an application by a client ID. It is public, not a secret, and is compiled into
Pallago. The owner registers "Pallago" on Twitch's developer console as a **Public** client (the
type that may use the device code flow) and supplies the ID. Debug builds may override it with the
environment variable `PALLAGO_TWITCH_CLIENT_ID`. A build with no client ID shows the Twitch screen
with "Twitch is not set up in this build" and nothing else.

### Connecting

The Twitch screen shows a Connect button. Pressing it starts the device code flow and shows the
short code, a button that opens `verification_uri` in the browser, and a Cancel button. Pallago
polls at the interval Twitch gave until the streamer approves, the code expires, or they cancel.

Pallago asks for one scope, `channel:manage:predictions`. It stores the scopes Twitch granted. The
required scopes are a list in code; when a later version needs more than were granted, the screen
shows "Reconnect to grant new permissions" instead of failing. That is how the next project will
add its scopes.

After login Pallago calls `Get Users` for the account's id, login name and `broadcaster_type`. If
the channel is neither Affiliate nor Partner, the connection stays but the predictions section
explains that Twitch offers predictions only to Affiliates and Partners, and every start control
is disabled.

Disconnect revokes the token at Twitch (best effort), deletes it from the keychain, and closes the
event stream.

### Token care

- Tokens live in the operating system's keychain (macOS Keychain, Windows Credential Manager, the
  Secret Service on Linux), behind a new seam so tests use a fake. The settings file holds only
  the login name, user id and granted scopes.
- If the keychain is unavailable (for example a Linux desktop with no Secret Service), connecting
  fails with a plain message. There is no fallback to a plain file.
- Refresh tokens are single-use. So exactly one task refreshes at a time; the new refresh token is
  saved to the keychain before the new access token is used; other requests wait for it.
- A request that gets a 401 refreshes once and retries once. If the refresh is refused, Pallago
  moves to "signed out, please reconnect", cancels nothing at Twitch (it cannot), and stops.
- `/validate` runs at start and hourly, as Twitch requires.
- Tokens never reach a log line, an error string, the settings file, or the screens.

### The live event stream

One WebSocket, built on the existing `Connector` and `Transport` seams, open only while an account
is connected and the predictions feature is on.

- On the welcome message it subscribes, within the 10 seconds, to the prediction begin, lock and
  end events for the streamer's channel.
- It follows Twitch's keepalive rule: no message within the announced timeout means reconnect.
- On `session_reconnect` it connects to the given URL, waits for that welcome, then closes the old
  socket. Subscriptions carry over.
- After any reconnect that was not that seamless kind, it subscribes again and re-reads the
  current prediction with `Get Predictions`, because events may have been missed.
- It handles the revocation message by dropping to "signed out" when the reason is a revoked
  authorization.
- It is written as a list of subscriptions in and a typed event enum out, so the next project adds
  a subscription type and an enum variant, nothing more.

### The prediction engine

A pure state machine in `pallago-core`, like `session.rs`: `(state, input) -> (state, commands)`.
No sockets, no clock of its own.

Inputs:

- From the room: I checked a location, and the class of what was there; I received an item (its
  class and who sent it); the stuck meter filled or cleared, with the reason; the room dropped,
  came back, or was left on purpose; a release, collect or goal happened.
- From Twitch: a prediction began, locked or ended (with its id and status); a request succeeded
  or failed.
- From the streamer: start question X; cancel; change settings; pause or resume auto-start.
- A clock tick with the current time.

Commands out: create a prediction, lock it, resolve it with an outcome, cancel it.

Item class is whatever the existing `item_kind` in `session.rs` says, so cards and predictions
never disagree. Today that is: key item (Archipelago's "progression") first, then useful, then
trap, then filler. An item flagged both progression and trap is therefore a key item.

Where each input comes from (designer's calls, made after the builder check):

- **The engine has its own feed from the session reducer.** It does not read the overlay's item
  outbox (`take_items`), which has one consumer, and it does not depend on `overlay_tick`. It
  works with the overlay off and while the overlay's Preview runs. The stuck calculation is shared
  code, called by both.
- **"I received an item" comes from `ReceivedItems`,** which carries the class and the sender, is
  re-sent in full after a reconnect, and is de-duplicated by index. So received items are never
  missed across a drop.
- **"What was at the location I checked" comes from the `ItemSend` chat line,** the only place the
  room reports it. Those lines are not replayed after a reconnect.
- **The count of my checks comes from my checked location ids,** which are re-sent on reconnect.
- **Items given from the server console (`/send`, location below zero) are ignored by every
  question.** They are not checks and have no player as sender.
- **One clock.** The app passes the current time into the engine; the engine never reads a clock.
  "The lock" is the moment Pallago receives Twitch's lock event, on that clock. Tests drive it with
  tokio's paused clock.

Life of one prediction:

1. **Betting.** Created at Twitch with the betting window (default 90 seconds, streamer may set 30
   to 300). Nothing that happens in the room during betting counts.
2. **Counting.** Starts when Twitch reports the lock. Room events now decide the outcome.
3. **Settled or cancelled.** Pallago resolves with the winning outcome, or cancels.

If Pallago's create request is refused because another prediction is running, it reports "another
prediction is already running" and does nothing else.

### The five questions

Titles and outcomes are fixed strings within Twitch's limits, except where they carry names.

1. **Key item soon?** "Key item in my next 10 checks?" Yes / No. Counts my location checks after
   the lock. Yes as soon as I receive a key item from anyone, my own world included. No when the
   tenth check passes without one. The count (10) is a setting, 3 to 30.
2. **Next check.** "What's in my next check?" Key item / Useful / Filler / Trap. Settled by the
   class of the item at the first location I check after the lock, whoever receives it. If two
   or three are reported together, the first one the server reports decides.
3. **Who sends it?** "Who sends my next key item?" One outcome per other player, plus "My own
   game". Settled by the sender of the next key item I receive after the lock. The outcomes are
   fixed when the prediction is created; if the sender is not among them (a player who joined
   later), the prediction is cancelled. Offered only when that makes 2 to 10 outcomes. Names longer than 25 characters are cut with an ellipsis, and two
   names that would become identical are told apart with a number.
4. **Pace.** "Checks in the next 15 minutes?" Four ranges fixed when the prediction is created,
   built around the number of checks in the last 15 minutes (with no history: 0-4, 5-9, 10-14,
   15+). Settled 15 minutes after the lock by the count of my checks in that time.
5. **Unstuck.** "How long until I'm unstuck?" Under 5 min / 5 to 15 min / Over 15 min. Offered only
   while the overlay's stuck meter is full. Time runs from the lock, however long the meter was full
   before it. Settled when the meter clears because something became reachable, or at 15 minutes
   as "Over 15 min" without waiting further. The meter also reads "not stuck" when the connection
   is lost, when the availability helper fails or restarts, and when the slot finishes; none of
   those is a real clear, and each cancels the prediction. If the meter clears during betting, the
   prediction is cancelled. Availability can lag by up to 30 seconds, which is accepted.

Rules for all five:

- **Time limit.** Questions 1 to 3 are cancelled if still undecided 30 minutes after the lock.
- **Room dropped.** If the connection drops and Pallago is reconnecting by itself, it waits up to
  2 minutes. Archipelago re-sends checked locations and received items on reconnect, so questions
  1, 3 and 4 carry on with correct counts. Past 2 minutes they are cancelled. Question 2 is
  cancelled if a check happened during the gap, because what was in it is not replayed. Question 5
  is cancelled at once on a drop.
- **Room left on purpose.** Disconnecting or joining another room cancels the open prediction at
  once, with no wait.
- **Release, collect and goal.** These check many locations at once without the streamer playing
  them. If one happens while counting, or more than three of my locations become checked in a
  single server message, questions 1, 2 and 4 are cancelled. Question 3 carries on: a key item
  that arrives that way still has a real sender.
- **Quitting.** On a normal quit Pallago cancels its open prediction. It also saves the id of its
  open prediction in settings; at the next start, if Twitch still shows that prediction open or
  locked, Pallago cancels it.
- **Someone else acts.** If a moderator cancels or resolves Pallago's prediction by hand, Pallago
  accepts that and moves on. Pallago never locks, resolves or cancels a prediction whose id it did
  not create.
- **Hints.** None of the five is decided outright by a hint, so none is withheld because of hints.
  Hints can tilt the odds (a hint may show that a key item sits in Sam's world); that is accepted,
  since viewers see the same hints. Any future question that a hint could decide outright must not
  be offered once Pallago holds that hint.

### Auto-start

Each question type has an auto-start switch, off by default. With at least one on, and while the
room is connected:

- When no prediction is running at Twitch, Pallago waits a gap (default 2 minutes, 0 to 30) after
  the last one ended, then opens the next eligible auto-start question in rotation.
- A prediction started by someone else counts as running: Pallago waits for its end event.
- A "Pause" control stops auto-start until resumed. It does not cancel the open prediction.
- A manual start by the streamer is always allowed when nothing is running, and does not disturb
  the rotation.

### The Twitch screen

A new screen reached from a Home tile, in both colour schemes:

- **Account:** not set up in this build / Connect / the code with Open Twitch and Cancel /
  connected as a name with Disconnect / signed out, reconnect / keychain unavailable.
- **Predictions:** the five questions, each with a one-line description, a Start button (disabled
  with the reason when it does not fit the room right now) and an auto-start switch. Settings for
  the betting window, the gap and the check count. Pause and resume.
- **Now:** the open prediction with its phase (betting, counting), what Pallago is waiting for
  ("4 of 10 checks, no key item yet") and Cancel.
- **Recent:** the last ten predictions with how each ended.

Each state is added to `e2e/states.ts` and gets a committed screenshot.

### Contract with the screens

Appended in a `// twitch:` block, following the overlay's pattern: an `Event::Twitch(TwitchView)`
that carries the whole view, and Backend methods for connect, cancel connect, disconnect, start a
question, cancel the open prediction, set a question's auto-start, set settings, and pause or
resume. The view never contains a token.

### Seams and tests

- A new HTTP seam (or an extension of `Fetch`) that can send a method, headers and a body; a
  keychain seam; the existing socket seams for the event stream. A fake Twitch in `testing.rs`
  scripts replies and events.
- The engine: a table of tests per question covering yes, no, every outcome, events during betting
  being ignored, the time limit, room loss within and past the grace period, a manual cancel, a
  manual resolve, a foreign prediction, and a refused create.
- Every title and outcome Pallago can generate is checked against the 45 and 25 character limits,
  including with very long and near-identical player names.
- Each rule under "Where each input comes from" and each cancel rule has a test: a drop with a
  check in the gap, a key item received in the gap, a collect burst, a console item, a late
  joiner as sender, and each false "clear" of the stuck meter.
- Tokens: the single-use refresh under two concurrent 401s; save-before-use; refresh refused;
  hourly validation with the paused clock.
- Event stream: welcome then subscribe in time; keepalive timeout; seamless reconnect; reconnect
  with resync.
- A test that fails if a token string appears in any `TwitchView`, log line or saved settings.

## Left to the builder

- Module and type names, the exact view shape, and the screen's layout within the house style.
- Which keychain library to use, with the reason stated.
- The exact formula for the pace ranges, as long as they are fixed at creation, cover every count,
  and fit 25 characters.
- Whether the HTTP seam extends `Fetch` or is new.
- How to split the work into streams.

## Not proven by this project

- Nothing here can be tried against real Twitch by the owner, who has no Affiliate channel. The
  tests prove Pallago's logic against a fake. Before release, a streamer with an Affiliate or
  Partner channel must run each of the five questions once. Twitch's own command-line tool has a
  mock API server; the builder may check whether it covers predictions and use it for a manual
  smoke test, but it does not replace the real run.
- Whether Twitch refuses a prediction on a channel that is not live, and what Twitch does with a
  prediction nobody settles, are not known. The design does not depend on either.

## Needs the owner

- Register "Pallago" at dev.twitch.tv/console as a Public client and supply the client ID. It is
  not a secret. The build can proceed against the fake without it.

## Builder's notes (2026-12-13)

### Twitch facts checked in the documentation

Read on dev.twitch.tv on 2026-12-13. Where the docs say more than the design, the docs win.

- Device code flow (docs/authentication/getting-tokens-oauth): the token poll sends `client_id`,
  `scopes`, `device_code` and the grant type, so `scopes` goes on every poll, not only the start.
  "Pending" is HTTP 400 with `message: authorization_pending`. The docs name no strings for a
  denied or expired code, so every other 400 is treated as "expired, connect again". Access tokens
  from this flow last 4 hours.
- Refresh (docs/authentication/refresh-tokens): a Public client refreshes without a secret.
  Device-flow refresh tokens are "for one time use only" and expire after 30 days. A refused
  refresh is 400 `Invalid refresh token`, or 401.
- Validate (docs/authentication/validate-tokens): "Your app must validate the OAuth token when it
  starts and on an hourly basis thereafter." The reply's field is `scopes` (plural).
- Revoke (docs/authentication/revoke-tokens): `POST /oauth2/revoke` with `client_id` and `token`.
- Get Users (docs/api/reference): `broadcaster_type` is `affiliate`, `partner` or empty.
- Create Prediction: title at most 45 characters, 2 to 10 outcomes of at most 25, window 1 to 1800
  seconds, scope `channel:manage:predictions`. Another running prediction is a 400. Another 400
  says "The broadcaster must have Channel Points enabled."
- End Prediction: RESOLVED or CANCELED needs the prediction ACTIVE or LOCKED.
- **Differs from the design's "from memory" list:** the docs pages read do not say that
  predictions need an Affiliate or Partner channel; they say Channel Points must be enabled. Channel
  Points exist only for Affiliates and Partners, so pallago keeps the `broadcaster_type` check, and
  a 400 from Create Prediction still shows Twitch's own message.
- Prediction events (docs/eventsub/reference/prediction): `channel.prediction.begin`,
  `.progress`, `.lock`, `.end`, version 1, readable with `channel:read:predictions` **or**
  `channel:manage:predictions`. The end event's `status` is lowercase `resolved` or `canceled`
  (the API's statuses are uppercase).
- EventSub WebSocket (docs/eventsub/handling-websocket-events, websocket-reference): message types
  `session_welcome`, `session_keepalive`, `notification`, `session_reconnect`, `revocation`;
  subscribe within 10 seconds of the welcome; no message within `keepalive_timeout_seconds` means
  reconnect and resubscribe; on `session_reconnect`, keep the old socket until the new welcome, and
  the new session keeps the subscriptions; revocation reasons `authorization_revoked`,
  `user_removed`, `version_removed`; at most 3 connections with enabled subscriptions per user
  token (moving through a reconnect URL does not count). Subscriptions are created with
  `POST /helix/eventsub/subscriptions` (202; 409 means it exists).

Checked in the bundled Archipelago (`MultiServer.register_location_checks`): for one check the
server sends the `ItemSend` line, then `ReceivedItems`, then the `RoomUpdate` with the new checked
location. So the key item found at the tenth check arrives before that check is counted, and
question 1 says Yes. Release, collect and goal arrive as `PrintJSON` of type `Release`, `Collect`
and `Goal`.

### Decisions the design left open

- Keychain library: `keyring` 4 (default features): macOS Keychain, Windows Credential Manager,
  and the Secret Service over pure-Rust D-Bus on Linux, so it builds on all three CI targets with
  no system library. One entry, service `pallago`, account `twitch`, holds both tokens as JSON, so
  the pair is saved in one write.
- The HTTP seam is a new `Http` trait (method, headers, body), not an extension of `Fetch`.
- Modules: `predictions` (the engine), `twitch_feed` (its feed from the session reducer),
  `twitch_auth`, `twitch_api`, `eventsub`, `twitch_net` (the real HTTP and keychain) and `twitch`
  (the service that runs them).
- Pallago never sends `LOCKED`: Twitch locks at the end of the window. If Twitch's lock is not
  heard within the window plus 60 seconds, the prediction is cancelled.
- Room events learned on reconnecting (checks and items from the gap) are marked as replayed. A
  replayed key item settles question 1 as Yes (fewer than the target checks had passed); replayed
  checks that reach the target cancel it, because the order is unknown. If Twitch's lock arrives
  while the room is down, the prediction is cancelled.
- More than three checks in one message cancels questions 1, 2 and 4 even when it is a reconnect's
  replay, as the design says.
- Pace ranges: with h checks in the last 15 minutes (history only after 15 minutes in the room),
  step s = max(2, ceil(2h/3)), ranges 0–(s−1), s–(2s−1), 2s–(3s−1), 3s+. Without history s = 5.
- Who sends: names over 25 characters keep 24 and gain "…"; duplicates (case-insensitive) gain " 2",
  " 3" and so on.
- Auto-start waits the gap after the room connects as well as after each prediction ends.
- If a Resolve is refused, pallago cancels instead. A Cancel that fails is retried every 30
  seconds; a lost login leaves the id saved for the next start to cancel.
- The event stream re-reads the channel's latest prediction after every subscribe, so a
  prediction someone else is running when pallago starts counts as running.
- Only a read of pallago's own prediction, by its id, can finish it. A read of the channel's latest
  prediction that shows another id, or none, does not: a stale read must not end pallago's record
  while its prediction is still open at Twitch. When the event stream is ready, the service reads
  the latest prediction and also pallago's own by id.
- Opening the event stream's socket times out after 10 seconds, on the first connect and on a
  move to a reconnect URL, so a hung connect falls into the normal back-off instead of stalling.
- While no account is connected, the saved id of pallago's open prediction is kept. When the login
  comes back (at start or after a new device login), that prediction is cancelled at once.
- The end event and a read both count: if Twitch reports pallago's prediction resolved or
  canceled by someone else, pallago records it as ended at Twitch and does not end it again.
