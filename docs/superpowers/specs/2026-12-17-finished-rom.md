# Finished ROM: games whose ROM is made on a website

Status: approved by the owner 2026-12-17 (option A: Final Fantasy works by myself, with friends and invited; words as written). Condition: the website's settings file is untrusted input, validated at the boundary (size, game, one player).

Final Fantasy and Final Fantasy Mystic Quest have no patch pallago can apply. The player makes the
finished ROM on the randomizer's website and brings it back. pallago explains the step, opens the
site in the player's browser when they press a button, and lets them pick the ROM. pallago never
uploads anything and never fetches from those sites.

## The two games differ in one way that shapes the flow

- **Final Fantasy: the website comes first.** finalfantasyrandomizer.com makes the ROM *and* the
  player's settings file (`.yaml`) in one go. Archipelago's own options for this game are just three
  blobs the site fills in; pallago's settings screen can't make them. So the settings file has to come
  from the site before pallago can shuffle a game. The ROM carries the player's name (PRG `0x07BCC0`,
  what the game's client logs in with) and "FINAL FANTASY" at PRG `0x07FFE3`.
- **Mystic Quest: the website comes last.** pallago's settings screen works as for any game; the
  shuffle makes a `.apmq` file; the player takes that file to ap.ffmqrando.net, which makes the ROM.
  The ROM's internal name (file offset `0x7FC0`, 21 bytes) is `MQ...`, and the `.apmq`'s `setup.yaml`
  holds the same name, so pallago can tell whether a ROM was made from *this* game's file.

## Where the step appears

The step reuses the start screen's existing checklist row "Your ROM" (the row Pokemon Emerald shows
when its ROM is missing: SetUp stops with "needs one more thing", the row has "Choose file…", then
Try again). For these games the row gets the site's words and buttons instead. No new screen, no new
question type.

| | Play by myself | Play with friends | I was invited |
|---|---|---|---|
| Final Fantasy | drawer → website step first (pick the two files), then the start runs with the ROM already chosen | same as by myself, for the host's own slot | Join → start; SetUp asks for the ROM they made before they sent their settings file |
| Mystic Quest | settings screen → start; SetUp asks for the ROM, offering the `.apmq` to take to the site | same, for the host's own slot | Join → start (patch from the room or the friend, as today); SetUp asks for the ROM |

The game drawer (Library) for both games explains the step before the player starts.

## Words

### Drawer, Final Fantasy
> Final Fantasy is made on its own website. There you choose your settings, turn on Archipelago in
> the Goal tab, and press Generate ROM. The site gives you two files: the game (.nes) and your
> settings file (.yaml). pallago doesn't send the website anything.

Buttons: **Open finalfantasyrandomizer.com**, **Play by myself**, **Play with friends**, link
**I was invited**. Play by myself and Play with friends open the usual next screen, where the name and
settings are replaced by the same sentence, **Open finalfantasyrandomizer.com** and **Choose the two
files…**; once both files check out it shows the name and file names and the start button enables.

### Drawer, Mystic Quest
> pallago shuffles Final Fantasy Mystic Quest like any game. The last step happens on
> ap.ffmqrando.net: you give it your ROM and the file pallago makes, and it gives you the game to
> play. pallago doesn't send the website anything.

Buttons as for any game: **Play by myself**, **Play with friends**; link **I was invited**.

### Start screen, SetUp row
- Final Fantasy (invited): title **Your Final Fantasy ROM from finalfantasyrandomizer.com**,
  detail "The .nes file the website gave you with your settings file." Buttons **Choose file…**,
  quiet **Open finalfantasyrandomizer.com**.
- Mystic Quest: title **Your Final Fantasy Mystic Quest ROM from ap.ffmqrando.net**, detail
  "On the website, choose your own ROM and this game's file, then Generate. Choose the ROM it gives
  you here." Buttons **Choose file…**, quiet **Open ap.ffmqrando.net**, quiet **Show the game's file**
  (reveals the `.apmq` in the file manager).

### Wrong file (shown in the row, in the hint colour; the row stays open)
- Not a ROM of this game at all: "That isn't a Final Fantasy ROM from finalfantasyrandomizer.com." /
  "…Mystic Quest ROM from ap.ffmqrando.net."
- The original, unrandomized ROM: "That's your original Final Fantasy ROM. Choose the one the website
  made." (FF: PRG too small or no name; MQ: internal name not `MQ`.)
- A ROM made for someone else or another game: "That ROM was made for Ash, but you're Bridge in this
  room." (FF, name in the ROM vs the slot) / "That ROM was made from a different game's file. Make it
  again from this game's file." (MQ, internal name vs the `.apmq`).
- Cancelled picker: nothing changes.

Once accepted, the ROM is remembered for that game (Continue doesn't ask again); it is never copied
or changed: RetroArch runs it where it is.

## The game file key

`finished_rom` in `games/final-fantasy.json` and `games/final-fantasy-mystic-quest.json`; the fields are
described in `games/README.md`. `made_from` says which way round: `settings` (site first, the slot name
is read from the ROM and must match the settings file and the room) or `patch` (pallago shuffles, site
last, the ROM's internal name must match the one in the `.apmq`). `site` must be `https://` and is
opened only when the player presses its button. `about` is the drawer's sentence.

## The settings file (Final Fantasy)

`play.py site-files <game> <rom> <yaml>` checks both files before anything is made: the settings file
at most 1 MiB, UTF-8 YAML, one document, `game` exactly the game, a non-empty `name`, and the ROM's
name equal to it. pallago then writes that YAML unchanged as the game's player file.
