#!/usr/bin/env python3
"""Builds desktop/crates/pallago-core/data/library-covers.json: Archipelago game name -> IGDB cover image id.

Run by hand with `mise run covers`; the app never calls IGDB, it only downloads the images this list names.
Standard library only. Reads IGDB_CLIENT_ID and IGDB_CLIENT_SECRET from the environment (the mise task loads
~/.config/pallago/secrets.env); they are sent only to Twitch and IGDB and never printed or written.

Titles: every official game from the dev helper (helper/.dev, `mise run setup`) and every community game in
the apworlds index, under the name the app looks it up by (see `collect_titles`). A game is matched only when
an IGDB game has exactly its title after `normalise`; a wrong cover is worse than none. helper/covers-overrides.json settles games the rule gets wrong: game name -> IGDB
game id, or null for "never a cover".

Matching by hand: `--missing` lists the titles still without a cover; `--debug <name>...` prints IGDB's search
results for each name (id, type, cover, year, platforms), so the right game's id can go in the overrides file;
`--ids <id>...` prints the same line for each IGDB game id, to check an override before it goes in.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from collections import deque
from dataclasses import dataclass
from pathlib import Path

HELPER = Path(__file__).resolve().parent
REPO = HELPER.parent
OUT = REPO / "desktop/crates/pallago-core/data/library-covers.json"
OVERRIDES = HELPER / "covers-overrides.json"
INDEX_URL = "https://raw.githubusercontent.com/silasary/apworlds/main/index.json"
SECRETS = "~/.config/pallago/secrets.env"

TOKEN_URL = "https://id.twitch.tv/oauth2/token"
GAMES_URL = "https://api.igdb.com/v4/games"
PER_SECOND = 4          # IGDB allows 4 requests per second
# IGDB's game_type: 0 main game; 8 remake, 9 remaster, 10 expanded game, 11 port. Everything else (DLC, expansion,
# bundle, mod, episode, season, fork, pack, update) is never a cover for the game itself.
RANK = {0: 0, 8: 1, 9: 1, 10: 1, 11: 1}
IMAGE_ID = re.compile(r"[A-Za-z0-9]{1,40}")   # the app checks the same, before it puts an id in a URL


def strip_qualifier(title):
    """Drops one trailing parenthesised qualifier: "Foo (DuckStation)" -> "Foo"."""
    return re.sub(r"\s*\([^()]*\)\s*$", "", title).strip()


def normalise(title):
    """Case, accents and punctuation do not matter: "Pokémon: Emerald" and "pokemon emerald" are one title."""
    text = unicodedata.normalize("NFKD", title.replace("&", "and"))
    text = "".join(c for c in text if not unicodedata.combining(c))
    return re.sub(r"[\W_]+", "", text.casefold())


def collect_titles(official, index, overrides=None):
    """The sorted, de-duplicated names the app looks covers up by. A listed world is named by its game name, or by
    its id when that is empty (as community.rs does); a non-null override's name is one too, since an installed
    world goes by the name Archipelago gives it, which the list may not have."""
    names = [g.get("game", "") for g in official.get("games", [])]
    names += [(m.get("game") or "").strip() or key for key, m in index.get("meta", {}).items()]
    names += [k for k, v in (overrides or {}).items() if v is not None]
    return sorted({n.strip() for n in names if n.strip()})


def search_title(name):
    """The title IGDB is searched for and matched against: "Manual_<Title>_<author>" is a game played by hand, so
    <Title>, split at its capitals to help the search (matching ignores spaces); any other name less a qualifier."""
    parts = name.split("_")
    if parts[0] == "Manual" and len(parts) > 1:
        title = " ".join(parts[1:-1] or parts[1:])
        return re.sub(r"(?<=[a-z])(?=[A-Z0-9])|(?<=[0-9])(?=[A-Za-z])", " ", title)
    return strip_qualifier(name)


def load_overrides(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def _kind(result):
    value = result.get("game_type", 0)
    if isinstance(value, dict):
        value = value.get("id", 0)
    return 0 if value is None else value


def _image(result):
    image = (result.get("cover") or {}).get("image_id")
    return image if isinstance(image, str) and IMAGE_ID.fullmatch(image) else None


def choose(title, results):
    """("match", image id), ("ambiguous", None) or ("none", None) for `title` among IGDB's search results."""
    key = normalise(strip_qualifier(title))
    seen, ranked = set(), []
    for r in results:
        if key and normalise(r.get("name") or "") == key and _kind(r) in RANK and r.get("id") not in seen:
            seen.add(r.get("id"))
            ranked.append((RANK[_kind(r)], r))
    if not ranked:
        return "none", None
    best = min(rank for rank, _ in ranked)
    top = [r for rank, r in ranked if rank == best]
    if len(top) > 1:
        return "ambiguous", None
    image = _image(top[0])
    return ("match", image) if image else ("none", None)


class ApiError(Exception):
    """A plain sentence; it never holds a URL, header or secret."""


def _http_post(url, headers, data):
    request = urllib.request.Request(url, data=data, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(request, timeout=60) as reply:
            return reply.status, reply.read()
    except urllib.error.HTTPError as e:
        return e.code, b""
    except urllib.error.URLError as e:
        raise ApiError(f"could not reach {urllib.parse.urlsplit(url).netloc}: {type(e.reason).__name__}") from None


class Igdb:
    """IGDB's /games endpoint, kept to PER_SECOND requests in any second."""

    def __init__(self, client_id, client_secret, post=_http_post, clock=time.monotonic, sleep=time.sleep):
        self._id, self._secret, self._post, self._clock, self._sleep = client_id, client_secret, post, clock, sleep
        self._token = None
        self._starts = deque(maxlen=PER_SECOND)

    def _login(self):
        body = urllib.parse.urlencode(
            {"client_id": self._id, "client_secret": self._secret, "grant_type": "client_credentials"}).encode()
        status, reply = self._post(TOKEN_URL, {"Content-Type": "application/x-www-form-urlencoded"}, body)
        if status != 200:
            raise ApiError(f"Twitch refused the IGDB credentials (HTTP {status}). Check IGDB_CLIENT_ID and IGDB_CLIENT_SECRET.")
        self._token = json.loads(reply)["access_token"]

    def _wait_turn(self):
        if len(self._starts) == PER_SECOND:
            self._sleep(max(0.0, self._starts[0] + 1.0 - self._clock()))
        self._starts.append(self._clock())

    def query(self, body):
        """One Apicalypse query on /games; returns the list of games. (Multiquery answers a `search` with [].)"""
        if self._token is None:
            self._login()
        headers = {"Client-ID": self._id, "Authorization": f"Bearer {self._token}", "Accept": "application/json"}
        for _ in range(5):
            self._wait_turn()
            status, reply = self._post(GAMES_URL, headers, body.encode())
            if status == 429 or status >= 500:   # too fast, or IGDB's own passing trouble (it answers 504 at times)
                self._sleep(1.0 if status == 429 else 5.0)
                continue
            if status != 200:
                raise ApiError(f"IGDB answered HTTP {status}.")
            self.last_reply = reply
            return json.loads(reply)
        raise ApiError(f"IGDB kept answering HTTP {status}.")


@dataclass
class Stats:
    looked_up: int = 0
    matched: int = 0
    ambiguous: int = 0
    none: int = 0
    overridden: int = 0
    empty: int = 0   # searches IGDB answered with no games at all, inside `none`


FIELDS = "fields name,game_type,cover.image_id;"


def build(igdb, titles, overrides):
    """(game name -> image id, Stats)."""
    mapping, stats = {}, Stats()
    pinned = {t: overrides[t] for t in titles if t in overrides}
    stats.overridden = len(pinned)
    ids = sorted({i for i in pinned.values() if i is not None})
    for start in range(0, len(ids), 500):
        chunk = ids[start:start + 500]
        found = igdb.query(f"{FIELDS} where id = ({','.join(map(str, chunk))}); limit 500;")
        by_id = {g.get("id"): _image(g) for g in found}
        for title, game_id in pinned.items():
            if game_id in chunk and by_id.get(game_id):
                mapping[title] = by_id[game_id]
    todo = [t for t in titles if t not in pinned]
    stats.looked_up = len(todo)
    for title in todo:
        results = igdb.query(f"search {json.dumps(search_title(title), ensure_ascii=False)}; {FIELDS} limit 25;")
        verdict, image = choose(search_title(title), results)
        stats.empty += not results
        if verdict == "match":
            mapping[title] = image
            stats.matched += 1
        elif verdict == "ambiguous":
            stats.ambiguous += 1
        else:
            stats.none += 1
    return mapping, stats


def render(mapping):
    """Sorted, one entry per line, so a diff shows exactly which games changed."""
    if not mapping:
        return "{}\n"
    lines = [f"  {json.dumps(k, ensure_ascii=False)}: {json.dumps(v)}" for k, v in sorted(mapping.items())]
    return "{\n" + ",\n".join(lines) + "\n}\n"


def run(env, titles, overrides, out, igdb, clock=time.monotonic, sleep=time.sleep, log=sys.stderr):
    missing = [k for k in ("IGDB_CLIENT_ID", "IGDB_CLIENT_SECRET") if not env.get(k)]
    if missing:
        print(f"Missing {' and '.join(missing)}. Put IGDB_CLIENT_ID and IGDB_CLIENT_SECRET in {SECRETS}.", file=log)
        return 1
    try:
        if not isinstance(igdb, Igdb):   # tests pass a fake transport; main passes the real one
            igdb = Igdb(env["IGDB_CLIENT_ID"], env["IGDB_CLIENT_SECRET"], igdb, clock, sleep)
        mapping, stats = build(igdb, titles, overrides)
    except ApiError as e:
        print(f"IGDB lookup failed: {e}", file=log)
        return 1
    Path(out).write_text(render(mapping), encoding="utf-8")
    print(f"looked up {stats.looked_up}: matched {stats.matched}, skipped as ambiguous {stats.ambiguous}, "
          f"no match {stats.none} ({stats.empty} had no IGDB results at all); {stats.overridden} settled by overrides; {len(mapping)} covers in {Path(out).name}",
          file=log)
    return 0


def debug_search(igdb, title, out=sys.stdout):
    """Prints what IGDB's search returns for one title: each result's name, id, game_type and cover image id,
    and what `choose` makes of them. Never prints a header or the token."""
    results = igdb.query(f"search {json.dumps(search_title(title), ensure_ascii=False)}; {DEBUG_FIELDS} limit 25;")
    for r in results:
        print(_describe(r), file=out)
    print(f"{len(results)} results; verdict: {choose(search_title(title), results)}", file=out)


def describe_ids(igdb, ids, out=sys.stdout):
    """Prints one line per IGDB game id, as `debug_search` does, to check an override before it goes in."""
    found = {g.get("id"): g for g in igdb.query(f"{DEBUG_FIELDS} where id = ({','.join(map(str, ids))}); limit 500;")}
    for i in ids:
        print(_describe(found[i]) if i in found else f"{i}: no such game", file=out)


DEBUG_FIELDS = FIELDS.rstrip(";") + ",first_release_date,platforms.abbreviation;"


def _describe(r):
    date = r.get("first_release_date")
    year = time.gmtime(date).tm_year if isinstance(date, int) else "?"
    platforms = ",".join(p.get("abbreviation") or "?" for p in r.get("platforms") or [])
    return (f"{r.get('name')!r} id={r.get('id')} game_type={r.get('game_type')!r} "
            f"cover={(r.get('cover') or {}).get('image_id')!r} {year} {platforms}")


def missing(titles, mapping, overrides):
    """The titles with no cover that no override has settled: what is left to match by hand."""
    return sorted(t for t in titles if t not in mapping and t not in overrides)


def official_titles_json():
    """`catalog.py roms` from the dev helper: every game the bundled Archipelago has loaded."""
    dev = HELPER / ".dev"
    python = dev / "venv" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    if not python.exists():
        raise SystemExit("helper/.dev is missing. Run `mise run setup` first.")
    with tempfile.TemporaryDirectory() as user_dir:
        env = {**os.environ, "SKIP_REQUIREMENTS_UPDATE": "1", "PYTHONPATH": str(dev / "Archipelago"),
               "PALLAGO_AP_USER_DIR": user_dir}
        run = subprocess.run([str(python), str(HELPER / "catalog.py"), "roms"], cwd=dev / "Archipelago", env=env,
                             capture_output=True, text=True, check=True)
    return json.loads(run.stdout.strip().splitlines()[-1])


def main():
    env = os.environ
    if sys.argv[1:] == ["--missing"]:
        with urllib.request.urlopen(INDEX_URL, timeout=60) as reply:
            overrides = load_overrides(OVERRIDES)
            titles = collect_titles(official_titles_json(), json.load(reply), overrides)
        print("\n".join(missing(titles, json.loads(OUT.read_text(encoding="utf-8")), overrides)))
        return 0
    if sys.argv[1:2] in (["--debug"], ["--ids"]) and len(sys.argv) > 2:
        if any(not env.get(k) for k in ("IGDB_CLIENT_ID", "IGDB_CLIENT_SECRET")):
            return run(env, [], {}, OUT, None)
        try:
            igdb = Igdb(env["IGDB_CLIENT_ID"], env["IGDB_CLIENT_SECRET"])
            if sys.argv[1] == "--ids":
                describe_ids(igdb, [int(i) for i in sys.argv[2:]])
            else:
                for title in sys.argv[2:]:
                    print(f"== {title}")
                    debug_search(igdb, title)
        except ApiError as e:
            print(f"IGDB lookup failed: {e}", file=sys.stderr)
            return 1
        return 0
    if any(not env.get(k) for k in ("IGDB_CLIENT_ID", "IGDB_CLIENT_SECRET")):   # fail before the slow steps
        return run(env, [], {}, OUT, None)
    with urllib.request.urlopen(INDEX_URL, timeout=60) as reply:
        index = json.load(reply)
    overrides = load_overrides(OVERRIDES)
    return run(env, collect_titles(official_titles_json(), index, overrides), overrides, OUT, _http_post)


if __name__ == "__main__":
    sys.exit(main())
