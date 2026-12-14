# The overlay feed

Pallago's stream overlay reads one live feed, and so can your own page. This is its reference.

## Reaching it

Turn the overlay on in Pallago (Home → **Stream overlay** → **Show the overlay to OBS**). The feed
is then at

    http://127.0.0.1:38291/feed

(38291 is the default port; the Overlay screen shows the one in use). Pallago listens on
`127.0.0.1` only, so the feed is reachable from this computer and nowhere else.

- **GET only.** Any other method gets `405`.
- **Host check.** The `Host` header must be `127.0.0.1:<port>` or `localhost:<port>`; anything else
  gets `403`. This stops a website from reaching the feed through a DNS trick.
- **No CORS.** Pallago sends no `Access-Control-*` headers, so a page from any other origin
  (a website, or a local file) can't read the feed in a browser. Read it from a program instead
  (curl, a Python or OBS script), or serve your own page from a small local server that also
  passes `/feed` through, so the page and the feed share an origin.
- Pallago's own widget pages are at `/overlay/cards`, `/overlay/map`, `/overlay/stuck` and
  `/overlay/recap`. Every other path is `404`.

## Format

The feed is [server-sent events](https://html.spec.whatwg.org/multipage/server-sent-events.html): one
long HTTP response of `text/event-stream`, made of frames like

    event: stuck
    data: {"v":1,"kind":"moving","inLogic":3}

Each frame has an `event:` line naming it and one `data:` line of JSON. Every payload has `v: 1`,
the feed's version; a future incompatible change raises it. Ignore fields you don't know.

On connect the feed sends a `snapshot` with the whole current state, then one event per change.
A page that reconnects therefore never shows stale state. Browsers reconnect on their own (the
feed asks for a retry after one second). A connection that falls far behind gets a fresh
`snapshot` instead of the events it missed.

**Preview.** The Overlay screen's **Preview** button plays a short scripted sequence through the
same feed: a `snapshot` with `"preview": true` (a made-up room), a few `item` events with
`"preview": true`, the recap shown and hidden, then a `snapshot` of the real state again. Preview
never changes the statistics.

**No spoilers.** The feed carries only what the streamer can already see in Pallago. Item events
come from the server's live item messages, which every player in the room receives; "who holds my
item" appears only when a hint has revealed it.

## Events

### `snapshot`

The whole state. Sent first on every connection, and whenever the room or Preview changes.

```json
{
  "v": 1,
  "connected": true,
  "ownSlot": 1,
  "players": [
    { "slot": 1, "name": "Bridge", "game": "Pokemon Emerald", "finished": false, "own": true, "sent": 4, "active": 9 },
    { "slot": 2, "name": "Mara", "game": "A Link to the Past", "finished": true, "own": false, "sent": 7, "active": 8 }
  ],
  "stuck": { "kind": "moving", "inLogic": 3 },
  "stats": {
    "checksAtStart": 48, "checksNow": 112, "total": 273,
    "bestGift": { "item": "Hookshot", "from": "Mara" },
    "longestStuckMs": 1380000,
    "topSender": { "name": "Mara", "count": 14 },
    "sentOut": 12
  },
  "recap": false,
  "preview": false
}
```

- `connected`: the streamer is in a room (or reconnecting to it). When false, `players` is empty.
- `players`: everyone on the streamer's team. `finished`: reached their goal (read from the
  server's published client status). `sent`: items they sent this session. `active` rises with
  each item event they take part in (0 for none this session), for choosing the busiest players.
  Archipelago doesn't tell a client how far other players are, so there is no percentage for them.
- `stuck` and `stats`: as in the events below. `recap`: the recap card is showing.

### `item`

One item sent in the room, from the server's live item message. Items replayed on connect or
reconnect make no event.

```json
{
  "v": 1,
  "id": 17,
  "sender": 2, "senderName": "Mara",
  "receiver": 1, "receiverName": "Bridge",
  "item": "Hookshot",
  "kind": "progression",
  "location": "Kakariko Well",
  "role": "receiver",
  "preview": false
}
```

- `kind`: `progression`, `useful`, `filler` or `trap`, from the item's flags.
- `item` is named in the receiver's game; `location` (where it was found) in the sender's.
- `role`: the streamer's part: `sender`, `receiver`, `both` (they found their own item) or
  `neither`.
- `id` is unique for this run of Pallago.

### `players`

The player list changed: someone finished, or sent an item.

```json
{ "v": 1, "players": [ { "slot": 1, "name": "Bridge", "game": "Pokemon Emerald", "finished": false, "own": true, "sent": 5, "active": 10 } ] }
```

### `stuck`

Whether the streamer has reachable checks. `kind` is one of:

```json
{ "v": 1, "kind": "moving", "inLogic": 3 }
{ "v": 1, "kind": "stuck", "sinceMs": 1797206400000, "waitingOn": [ { "item": "Hookshot", "holder": "Mara", "location": "Kakariko Well" } ] }
{ "v": 1, "kind": "unknown", "done": 112, "total": 273 }
{ "v": 1, "kind": "finished" }
```

- `moving`: `inLogic` unchecked locations are reachable.
- `stuck`: none are, since `sinceMs` (Unix time in milliseconds). `waitingOn` names at most two of
  the streamer's own unfound progression items that a hint has revealed, and whose world holds
  them; it is empty without such a hint.
- `unknown`: not in a room, Pallago's tracker can't work out what is reachable in this game, or
  every check is done but the goal is not, so only checks done out of the total are known. Never
  treat this as stuck.
- `finished`: the streamer reached their goal.

### `stats`

The session's statistics changed. A session runs from connecting to the room until disconnecting
or pressing **Reset session**, and is kept in memory only. Reset leaves a stuck stretch in progress
running: `stuck.sinceMs` does not change.

```json
{
  "v": 1,
  "checksAtStart": 48, "checksNow": 113, "total": 273,
  "bestGift": { "item": "Hookshot", "from": "Mara" },
  "longestStuckMs": 1380000,
  "topSender": { "name": "Mara", "count": 15 },
  "sentOut": 12
}
```

- `checksAtStart`: `null` before the session has connected.
- `bestGift`: the most recent progression item received from another player, or `null`.
- `longestStuckMs`: the longest *finished* stuck stretch; add the current one from `stuck.sinceMs`
  yourself. `null` while availability has never been known this session.
- `topSender`: who sent the streamer the most items, or `null`.
- `sentOut`: items the streamer sent to other players.

### `recap`

The streamer pressed **Show recap** or **Hide recap**, their slot reached its goal (which shows
it), or Preview showed or hid it.

```json
{ "v": 1, "visible": true }
```
