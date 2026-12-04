# Doubloon

**A Fortnite companion that reads your screen, not your memory.**

Doubloon watches the notification column of your screen, reads the `+600XP` chest
toast (or a labelled `+600 XP CHEST` pop-up) the game already shows you, and
keeps an append-only ledger of every chest. It reads
your pass and quest screens with the OCR engine Windows already ships, tracks the
Battle, Music and OG Pass, keeps quest progress and the XP still on the table,
keeps an optional list of any cosmetics you choose to record, and tells you the
truth about the token odds: 1 in 137,500 per chest, no matter how many you open.

**The Captain's Table** turns that record into a plan. It prices the five
treasure tiers the same way it prices the token — expected chests, chance
before the season closes — and then names the cheapest one that can actually
finish, the next guaranteed reward on the calendar, and what a budget of chests
is really worth. It is one tab, one primary move, and no fake progress bars.

**New in 1.0:** a local share card, a week-in-review panel, and Pirate Shop
activation tracking. The table now tells you when an owned token is still
sitting unactivated, how many days of the 14-day shop window are left, and
when the 2026 deadline closes. The share card renders locally as a PNG; the
weekly review reads only the ledger. Neither uploads anything.

It is a Rust binary with a Win32 overlay and a local dashboard. It does not touch
the game process, inject a DLL, hook the swap chain, or synthesise input.

[![CI](https://github.com/bindlez/doubloon/actions/workflows/ci.yml/badge.svg)](https://github.com/bindlez/doubloon/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-f2c14e.svg)](LICENSE)
![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%2F11-9187a6.svg)

The 1.0 release notes are in [`CHANGELOG.md`](CHANGELOG.md). A `v*` tag builds the
Windows ZIP and SHA-256 checksum; the release workflow does not need a runtime or
any secrets beyond the repository token.

![Collection](docs/screens/collection.png)

## What it does

**Answers what to do next.** The Captain's Table is a new front door: a live
headline that changes with the calendar, a five-tier chart with real expected
costs (about 621 chests to close the loading screens, about 3.57 million for the
gold outfits), a budget slider priced by the server, and the next dated reward
with a countdown and an **I was there** button that writes attendance to the
ledger. Its default budget is the hours you
actually play, measured from the last week — not every hour the season has left.
It exports the dates as an `.ics` file. The
planner itself is `plan.rs` in the core, so its decisions are unit-tested
without a screen or a game.

**Counts chests while you play.** Capture → change gate → Windows' own OCR →
strict pop-up classifier → one debounced ledger row. The overlay updates when the
number changes, not on a frame timer. It shows one number and a `+1` pulse; the
rest waits until after the match.

**Reads the screen for real.** The Scan tab OCRs the whole game window and shows
every line it recognized in a box over the captured frame. Pass levels and track
lengths are parsed out of the text (`LEVEL 63`, `63 / 100`, `TIER 28`), shown with
the line that produced them, and written to the ledger only when you press **Use**.
A screen that says nothing is not guessed at.

**Shows when you play, not just how much.** Insights adds a 24-hour profile —
every chest in the ledger bucketed by local hour — and the best day on record, so
the history answers "when do I actually get chests" as well as "how many".

**Tracks the three passes you are already grinding.** Battle Pass, Music Pass and
OG Pass get one card each: level, track length, progress and what is left. Every
pass levels from the same Season XP, so one match moves all of them, but the tracks
differ — 80,000 XP per Battle/OG level once the Battle Pass's early curve flattens,
160,000 per Music tier. Track lengths change between seasons and are editable;
the card labels a shipped number as `default` until you correct it.

**Tracks the quests you are working on.** The Quests tab is a ledger of quest
progress: read a quest screen in Scan and each parsed quest becomes a candidate
you can track, or type one in. A tracked quest keeps its target, its progress bar
and its XP reward, so the tab can answer the only question quests have — *how much
is left* — as a list and as one XP number. Re-reading the same screen updates a
quest instead of adding a duplicate, `+1`/`−1` and the number fields move progress,
and a completed quest stays in the list with its XP marked earned. The daily and
weekly reset clocks (00:00 UTC, Thursday for weeklies) are shown beside them.

**Keeps a locker you choose.** The Locker tab is optional and catalogue-free:
paste any cosmetics you own — one name per line, or a CSV/TSV/JSON with names and
optional type, rarity and source — and they become searchable rows with stable ids.
Re-importing updates instead of duplicating, rows export back to CSV or JSON, and
nothing is fetched from Epic or any cosmetic site. The 25 Treasure Hunters stay a
separate, finite collection; the locker is for everything else.

**Separates the two lanes.** The collection (25 cosmetics) gets progress language,
a checklist and a completion bar, because it is finite. The token gets one
percentage and no bar, because chests are independent trials and "progress toward
the token" would be a lie with an animation.

**Keeps the history you can check.** Session history is grouped from the ledger by
match id, not from a summary record, so a superseded or compacted match cannot
leave a ghost session behind. Everything exports: the raw JSONL ledger, or a CSV of
chest rows for a spreadsheet.

**Makes something you can keep.** The header's **Share** button renders a
1200×630 season card from the current ledger and downloads it as a PNG. It is a
local Canvas render: no account, no font fetch, no upload. With no chests it says
so rather than inventing a season; with the token owned it marks the lottery
closed instead of drawing a fake bar.

**Reviews the week you actually had.** Insights opens with a week-in-review
panel: this week versus the previous seven days, active days, best day on record,
longest streak, recent sessions, and observed team chests as a separate floor.
It is a recap of the ledger, not a forecast or a scoreboard.

## Screenshots

| Passes | Scan |
| --- | --- |
| ![Passes](docs/screens/passes.png) | ![Scan](docs/screens/scan.png) |

| Insights | Odds |
| --- | --- |
| ![Insights](docs/screens/insights.png) | ![Odds](docs/screens/odds.png) |

| Locker | Session |
| --- | --- |
| ![Locker](docs/screens/locker.png) | ![Session](docs/screens/session.png) |

## Install

### Download

Grab `doubloon.exe` from [Releases](../../releases). It is a single unsigned
Windows binary — no installer, no runtime, no model files. Windows SmartScreen will
warn about an unsigned executable; that is expected.

Requirements:

- Windows 10 or 11, 64-bit.
- **Windowed Fullscreen** (borderless). True exclusive fullscreen bypasses DWM: it
  cannot be captured and no overlay can draw over it.
- An OCR recognizer for your HUD language. English (United States) is installed on
  most machines; if not, Settings → Time & Language → Language → English (US) →
  Optional features → OCR. `doubloon selftest` tells you what it found.

### Build from source

```bash
git clone https://github.com/bindlez/doubloon
cd doubloon
cargo build --release
./target/release/doubloon.exe selftest
```

Rust 1.82 or newer. The only Windows dependency is the WinRT OCR API, which is
part of the OS.

## Quick start

```bash
./target/release/doubloon.exe run
```

It prints a dashboard URL with a random session path and opens it.

1. **Setup → Auto-detect region**, with a `+600 XP CHEST` pop-up on screen. It asks
   the game window for its own surface (`PrintWindow`), OCRs the whole client area,
   finds the pop-up and saves a padded box around it as a fraction of the client
   area. If no pop-up is visible, use **Grab frame** and drag the box yourself —
   the manual region is always the fallback.
2. **Test read.** It captures the saved region once and runs OCR. You should see the
   pop-up text and `counted as chest`.
3. Play. The overlay sits in a corner of the game window and pulses `+1` when a
   chest lands.

For passes: open the pass screen in Fortnite, switch to **Scan**, press **Read
screen**, and press **Use** beside each reading you want to keep. Nothing is saved
until then.

The dashboard also has deep links (`#plan`, `#passes`, `#quests`, `#scan`, `#locker`, …)
and number-key shortcuts `1`–`9`, and remembers the tab you were on.

## The Scan tab, and what it refuses to do

The screen reader captures the game window's client area at native resolution,
downscales only if the OCR engine's 2600 px limit requires it, and keeps every
recognized line with its bounding box. The boxes are drawn over the capture, so a
bad read is visible rather than mysterious.

The parser is deliberately small and conservative:

- a pass is named only by a heading it recognizes (`BATTLE PASS`, `MUSIC PASS`,
  `FESTIVAL`, `OG PASS`);
- a level comes from `LEVEL n`, `TIER n` or `LVL n`;
- a `level / track` pair is only trusted inside a named pass, or when the word
  `LEVEL`/`TIER` is on the same line;
- both sides of a pair must be between 1 and 500, so `43,200 / 80,000 XP` can never
  be read as level 43 of 100;
- the first number wins when a screen disagrees with itself, and the line it came
  from is shown next to the reading.

### Automatic chest setup

A line containing the word `CHEST` is the anchor. Nearby lines (within three text
heights, over the same horizontal area) become one box; `XP`/`+`, a rarity and a
second line raise the confidence. The saved region is the union box plus margin,
never narrower than a sixteenth of the client area, expressed as a fraction so a
resolution or HUD-scale change does not break it. The Scan tab shows the box and
the dashed region it would save, with **Use as chest region**.

The pop-up often carries no label at all: this season it is a bare `+600XP`
toast in the notification column right of centre, about 11 px tall. A chest
awards exactly 600 XP, so that toast counts as a chest on its own;
`+200`/`+250` eliminations, `+900` and `+2,550` quests, and the tracker's
thousands do not.

The toast rule is written for what OCR actually produces, not for clean text:

- **lookalike digits** — `+6OOXP`, `+6O0 XP`, `+ 6O0xp`. `O`/`Q` read as 0,
  `I`/`L` as 1, `S` as 5, `B` as 8, `Z` as 2, `G` as 6, but only inside the
  value run, and at least one real digit must be there. A word made entirely of
  lookalikes cannot pass;
- **split toasts** — `+600` on one line and `XP` on the next, within 2.6 text
  heights and horizontally overlapping, are one chest at slightly lower
  confidence;
- **two at once** — chests opened back-to-back can leave two of your own toasts
  on screen, so every distinct toast is counted, up to four; overlapping
  detections of the *same* toast are collapsed, and a labelled reading
  (`SPRITE CHEST`) wins over its bare XP line so the type survives; note that
  the label-only fallback can still mistake all-caps quest copy such as
  `THE CHEST` for a popup;
- **the gates** — a signed number is required (`+` or the `*` OCR substitutes for
  it), the value must be exactly 600, and the tracker's unsigned `1,000 xp`
  never qualifies. `+6000XP` is not 600;
- **HUD scale drift** — after a read that sees no text at all, the next read
  goes one upscale step higher, so a changed HUD scale costs one frame rather
  than a match. The retry is one attempt, at most every five seconds: a quiet
  notification column used to leave the bigger OCR pass switched on for the rest
  of the match;
- **one pop-up, one chest** — a toast that lingers across reads counts once;
  the counter only fires again after a read that saw nothing.

The live reader looks at that column: the default region is 46% of the client
width starting 48% across, and 36% of the height starting 14% down, which covers
the toast on both rows it prints on at 1080p. A config still holding the old
centre box (33%..67% across, 55%..67% down) is moved to it on load, because
nothing prints in the old box any more.

Counting during a match is a pace signal, not the final word. The count that
survives the match is a **replay**, imported with `doubloon replay <match.json>`:
it writes the match's chests as replay rows and supersedes every live row for
that match (`Replay supersedes OCR` in the ledger). The live count is worth
having because you can read it while looting; the replay is worth having because
it is right.

That is enforced twice, because one record is not a guarantee. `Supersede`
removes the live rows at import time, and every total, chart and session panel
also ignores live rows for any match that has replay rows — so an export and
re-import, a restored backup or a hand-edited ledger cannot reintroduce a
match's worse count and double it. The replay's number is the number.

### Blitz and Reload

The same toast counts in Blitz and Reload, but those chests are kept in their
own counters. They never enter the battle-royale totals, the token probability,
the quest arithmetic or the span the all-time rate divides by: those belong to
the mode the tool was built for, and a Reload chest is not progress toward it.

The live reader cannot know which mode you are in — Fortnite does not put the
playlist in the window title — so the mode is a setting (`live game mode` in the
dashboard, `game_mode` in `config.json`), and it only ever accepts `br`,
`reload` or `blitz`; anything else falls back to battle royale. A replay does
know: its transcript may name `game_mode`, or the playlist it reports is matched
(`…Reload…`, `…Blitz…`), and re-importing a match corrects a live row that was
recorded under the wrong mode.

### Replays: the count after the match

`doubloon replay match.json` reads a **transcript** — a small JSON file, not the
game's `.replay` container — and appends one synced batch:

```json
{
  "version": 1,
  "match_id": "replay-2026-12-02T19-14-52Z",
  "started_at": 1796256998,
  "duration": 812.5,
  "player": "me",
  "mode": "solo",
  "source": "timeline times from UnsavedReplay-2026.12.02-19.14.52.replay",
  "complete": true,
  "live_match_id": "live-2026-12-03T00:17:21Z",
  "chests": [
    { "time": 149.0, "actor": "Tiered_Chest_Athena_12", "kind": "normal" },
    { "time": 331.0, "actor": "Tiered_Chest_Athena_37", "kind": "sprite" }
  ]
}
```

`time` is seconds since the match started (the row's match-relative clock),
`kind` is `normal`/`rare`/`sprite`/`unknown`, and `disposition` may be
`searched` (default) or `broken`. `actor` is what makes an import idempotent:
the row id comes from it, so importing the same file twice writes nothing the
second time.

`complete` and `live_match_id` are what make an import safe:

- **`complete: true` is required.** A producer that died before reaching the end
  of the replay still leaves a perfectly valid JSON file with too few chests, and
  importing that would delete live rows that were right. Without the claim the
  import refuses; `--force` is the override for a file you have checked yourself.
- **An empty or team-only transcript cannot quietly wipe personal rows.** If the
  file has no chests, or no personal chests, but live or replay rows belong to
  the match it names, the import refuses and shows how many rows it would
  delete. A real zero-personal match is reachable with `--force`; re-importing
  the same team-only transcript changes nothing and does not need it.
- **`live_match_id` beats the clock.** A producer that recorded the match id is
  believed, and the report marks the link `named`. Only without it does the
  import guess: any live match with a row inside
  `[started_at, started_at + duration]`, and then *all* rows of that match, which
  covers a first toast that landed a second before the replay clock started.
  `--live-match ID` names it at import time instead.
- **A name that contradicts the clock is reported, not obeyed.** If the named
  match has no live row inside the replay window the report prints a `warn` line
  and the import still goes ahead — the name came from the producer.
- **How well the two agree.** The report prints `matched`, `replay-only`
  (personal chests the live counter missed), `team-only` (observed squadmate
  chests, which can never match a personal toast), `unattributed-only` (other
  or unnamed openers) and `live-only` (toasts the replay does not explain — a
  pop-up read twice, or an OCR false positive).
- **Corrections replace replay rows.** Re-importing a corrected transcript
  clears the old replay rows for that match before writing the new ones, so a
  changed opener or kind is a correction, not a second row.
- **Nothing when the file is bad.** The header clock, the duration and every
  chest time are validated before a single record is written; `--dry-run` prints
  the same report without writing.

### Producing a transcript from a real replay

`tools/replay-transcript` (Bun + the community parser) turns a replay file into
the JSON above:

```bash
bun install --cwd tools/replay-transcript
bun run tools/replay-transcript/index.ts \
  "$LOCALAPPDATA/FortniteGame/Saved/Demos/UnsavedReplay-2026.12.02-19.14.52.replay" \
  --times 4:15,9:31:sprite,12:10:broken --duration 900 \
  --complete --live-match live-2026-12-03T00:17:21Z
```

For a squadmate's chest, use `--team-times time@player`:

```bash
bun run tools/replay-transcript/index.ts \
  "$LOCALAPPDATA/FortniteGame/Saved/Demos/UnsavedReplay-2026.12.02-19.14.52.replay" \
  --times 4:15 --team-times 9:31:sprite@Duo --duration 900 --complete
```

That emits a version 2 `players` roster. The import still supersedes the live
rows for the match; the team rows are kept apart from every personal number.

A time may end in a kind (`:sprite`) and/or `:broken`. A smashed chest drops its
loot and rolls the token like any other chest, so it stays in the opened total;
the `broken` disposition only keeps it out of the in-game quest counter. The live
screen cannot see a smashed chest at all — it prints no `+600XP` toast — so this
is a replay-side fact. `:broken` is optional and defaults to searched.

The tool cannot know that you watched the replay to the end, so it refuses to
write a transcript until you pass `--complete`. That attestation is what lets
the import safely remove live rows for the match; without it, a missed chest
would delete a row that was right.

It computes everything that is easy to get wrong by hand: the match start from
the file name (Fortnite writes the local start time there), the match id, and
the `live_match_id` when you pass it. `--check <replay>` reports whether the
parser can read your game build at all.

Core does not decode Epic's `.replay` container, and the bundled JS parser
cannot read the current build either: it is Oodle-compressed with a net-field
layout that changes every build, and `fortnite-replay-parser` 1.4.8 (the newest)
fails on every replay here — August 2026 and December 2026 alike — inside its
net-field reader with “Too much was read”. Other trackers use patched parsers;
this one does not yet. That is why the chest times above come from the replay's own timeline,
which you read while watching: the times are yours, everything around them is
computed. The moment a parser handles the build, the decode replaces `--times`
and nothing downstream changes.

### Can it count a teammate's chests?

Not from the live screen. The `+600XP` toast is your own XP, and the in-game
Treasure Hunt counter only increments for the player who opens the chest; there
is no per-teammate chest counter in the HUD to read. A teammate's chest opened
far away is not network-relevant to your client at all.

A replay can show some of them: it records events around the recorder, so a
squadmate's chest near you can be attributed, while one across the map cannot.
Trackers that do this report teammate counts as `≥`.

Doubloon can carry those observed team chests today. A version 2 transcript
has a `players` roster and a `player` on each chest; the producer shortcut is
`--team-times 4:15@Duo,6:02@Duo`. The ledger stores `team:Duo`, the Session tab
shows **observed team chests** with the `≥` caveat, and those rows never enter
your personal totals, sessions, quest count or token odds. The automatic
replay decoder and opener attribution are still not shipped.

Replay duration cannot turn the observed chests into a total: the missing ones
are missing because of distance, not because recording stopped. See
[`docs/squad-chests.md`](docs/squad-chests.md) for the format and the
proximity-time estimate that could be honest once positions are available.

**Calibrate automatically** watches the whole game window (one full read every
1.2 s, for up to two minutes) instead of sampling one instant, and saves the
region the moment a pop-up appears. Dragging the box by hand remains the fallback
when no pop-up appears.

### Quests and cosmetics

The same scan groups quest lines under the heading above them, merges a lone
`1/5` or `5,000 XP` into the quest title above it, and turns a locker screen into
cosmetic candidates: a name is only offered when a type (`Outfit`, `Pickaxe`,
`Back Bling`, …) or a rarity (`Legendary`, `Epic`, …) sits in the same card.
Candidates are checked and added to the Locker tab explicitly; a scan never writes
to the ledger on its own. Dates like `12/05` are rejected as progress. When the
locker screen has no readable type or rarity labels, a recognised locker screen
(`LOCKER`, or three type tabs) offers every title-case name at 55% confidence
instead of returning nothing, and each name can be corrected in place before it
is added.

### Tracking quests

The Scan tab parses quest screens (`screen::quests`) and returns groups of titles,
progress pairs and XP rewards. The Quests tab takes those readings the rest of the
way:

- **A reading is a candidate.** Scanning never writes to the ledger. The last
  read's candidates wait on the Quests tab with **Track** buttons; **Track all**
  takes the lot, and each one is still an explicit press.
- **Ids are derived, not assigned.** `quest_id(group, title)` canonicalises case
  and whitespace and hashes the full text, so the same quest scanned twice — or
  retitled by a corrected reading — is one row. The same title under two headings
  is two quests, which is how the game presents it.
- **Progress is arithmetic.** A quest is complete when `have >= want`; there is no
  separate flag to forget. XP remaining counts a quest's reward once, and only
  while it is open, so the headline XP is an honest sum of what is on the table.
- **Every change is a record.** Progress edits, target changes, renames and
  removals append to the same JSONL ledger as chests, newest-wins per quest id,
  and compaction keeps the resolved row.

A quest screen read is the authority for that moment, not for the season: a
rescan overwrites the progress it can see, and it does not remove quests you have
not looked at.

### Study mode

The Scan tab can record the game window over time for tuning. While it runs, a
background thread asks the game window for its surface (never the desktop), reads
it with the same two-pass OCR, and writes to `%LOCALAPPDATA%\Doubloon\captures`:

| file | contents |
| --- | --- |
| `index.jsonl` | one line per scan: time, line count, OCR ms, hash, saved file |
| `scans.jsonl` | every scan in full: text, boxes, quests, cosmetics, chest |
| `scan-*.bmp`, `scan-*.json` | the frame for a settled screen, plus that same record |
| `chests.jsonl` | every chest pop-up: text, confidence, pixel box, normalized region |
| `chest-*.bmp` | a crop of the proposed live region for that pop-up |

Every pass appends its full OCR result to `scans.jsonl`. A frame is written when
the same screen reads twice in a row (a menu, a quest page, the locker), when a
chest appears, or after a quiet minute; **Capture once** records a single screen
without leaving recording on. Combat changes text every pass, so it does not fill
the disk with stills, while a menu settles and is kept. Frames are pruned to
1 GB, oldest first, chest crops last; `scans.jsonl` is never pruned. Because it
captures the window rather than the screen, opening the dashboard in front of
the game does not interrupt a recording.

No OCR path writes to the ledger. Applying a reading is one POST per press.

## Capture sessions and the testing SDK

Study mode is useful for tuning; a recording is also a dataset. `doubloon capture`
records the game window for a fixed time (ten minutes by default) through the same
Study pipeline and then folds the session into development artefacts:

```bash
./target/release/doubloon.exe capture --minutes 10
```

```
%LOCALAPPDATA%\Doubloon\captures\session-2026-12-03T20-44-48Z\
  session.json    counts, OCR latency, chest confidence, duration
  report.md       what the OCR saw: chests, passes, quests, menus and screens
  dataset.jsonl   one row per OCR pass: text, boxes, labels and frame name
  fixtures.json   one entry per unique meaningful screen, ready for a parser test
  gallery.html    saved frames with every OCR box and the proposed chest ROI
  scans.jsonl     the raw Study timeline (index/frames/chest crops as usual)
```

The bundle only reads. It never captures the desktop, never writes to the ledger
and never applies a reading. `doubloon captures [--dir PATH]` rebuilds the same
bundle from a session without recording again; with no `--dir` it uses the newest
session under `captures`, or a legacy flat recording. The Rust entry point is
`doubloon::captures::{summarize, write_bundle, latest_session}` for tools that
want the same analysis without shelling out.

A fixture keeps the OCR text, every line box, the parsed labels (chest, pass,
quests, cosmetics, menu) and the saved frame name. That is enough to reproduce a
parser result or add a screen to `selftest` without shipping the 8 MB BMP. The
gallery is the visual check: boxes are drawn in percentages, so it survives any
frame size, and the chest's proposed live region is the dashed rectangle.

## The Locker tab, and what it will not import

Tracking every cosmetic needs a catalogue, and a bundled catalogue is stale within
a week. Doubloon does not ship one and does not sign in to Epic. Instead the Locker
accepts what you already have:

```csv
name,type,rarity,source
Midas,outfit,Legendary,Item Shop
Renegade Raider,outfit,Rare,Season 1
```

Paste it, or choose a `.csv`, `.tsv`, `.txt` or `.json` file. The parser is
forgiving because exports are not standardised:

- **Plain text** — one name per line. A line may carry `name` plus tab- or
  pipe-separated `type`, `rarity`, `source`. Commas are not a separator here,
  because cosmetic names contain them.
- **CSV/TSV** — RFC 4180 quoting, with a header. `Name`, `Cosmetic Name`, `Item
  Name`, `Item`, `Cosmetic` and `Skin` are all accepted for the name column;
  `Type`/`Item Type`/`Kind`/`Category`, `Rarity`/`Tier` and
  `Source`/`Series`/`Season`/`Notes` are optional. A row whose `owned` column is
  `false`/`no`/`0` is skipped.
- **JSON** — an array of strings or objects, or `{ "items": [ … ] }`. Objects use
  `name` (or `displayName`/`itemName`) plus optional `type`, `rarity` and
  `source`; `owned:false`/`isOwned:false` is skipped.

Every imported row means owned. The id is `kind-slug(name)`, so `Midas` is the same
row whether it arrives as plain text or as a CSV with type `Skin`; importing it
again updates the metadata instead of adding a second Midas. A cosmetic with the
same name but a different type is a different row, which is why the type column is
worth filling in. An import is capped at 8 MB and 50,000 rows; rows past the cap
are counted back to you rather than dropped silently.

**FNLOCKER.GG and similar sites.** The cosmetic rankings site syncs a locker by
signing in to Epic on its own domain. It publishes no locker export and no
third-party API, and its terms prohibit bots, scripts and automation, so Doubloon
does not integrate with it, scrape it or ask for your Epic credentials. There is
nothing to connect: if the site gives you a list, copy it into the box; if it only
shows a grid, the manual list is the honest path. The same applies to any tracker
that requires an account.

Exports are `GET /api/locker/export?format=csv|json`; the CSV uses the same header
the importer understands, so it can be edited in a spreadsheet and imported back.

## Measured cost

`doubloon bench` on a composited 1920×1080 window, release build:

| Stage | Cost | Notes |
| --- | --- | --- |
| Capture (653×130) | **6.9 ms wall, ~0.3 ms CPU** | Flat with region size: an 8×8 grab costs the same as a 653×130 one. It is the compositor handing over a frame, not a pixel copy. |
| Frame fingerprint | **0.36 µs** | 192 luma samples, FNV-1a. This runs on every captured frame. |
| OCR, 2× upscale | **12.5 ms** | One pass per *changed* frame, at the capture rate. |
| Idle (game not foreground) | **0.0 ms of CPU in a 12 s run** | No capture, no OCR, just a window check twice a second. |
| Dashboard poll, 100,000-row ledger | **0.8 ms** | `/api/state` serves numbers derived once per ledger revision (and per minute for clock windows). Before that cache it was 138 ms per poll, every two seconds, holding the ledger lock the whole time. |
| **Playing, at 3 Hz** | **3.9% of one core** | The number that matters: the loop is reading, not sleeping. |
| Full-screen scan (manual) | **13–120 ms** | Only when you press Read screen. A 1080p client area measured about a tenth of a second. |
| Release binary | **~830 KB** | No runtime, no model files, no installer. |

The sampling rate is the only real knob, and it is deliberately low: a chest
pop-up lives for seconds, so 3 Hz is plenty and 30 Hz would cost ten times the CPU
for latency nobody can perceive. The first version of this gate waited for the
region to go *still* before reading, which a live 3D scene never does — measured at
1,003 captures and zero reads in a 45-second run. The gate fires on change,
rate-limited, on a `THREAD_PRIORITY_BELOW_NORMAL` worker. When the game is not
foreground it captures nothing and runs no OCR.

Measured, not asserted — run `doubloon bench` yourself, on your machine, with your
resolution and HUD scale.

## The ledger

One append-only JSONL file (`%LOCALAPPDATA%\Doubloon\ledger.jsonl`), folded into
memory on start:

```
{"op":"chest","event":{"match_id":"live-…","container_id":"live-000012", … }}
{"op":"find","find":{"item_id":"jam-london","source":"manual", … }}
{"op":"pass","id":"battle","level":42,"target":100}
{"op":"cosmetic","item":{"id":"outfit-midas","name":"Midas","kind":"outfit","rarity":"Legendary","source":"Item Shop"}}
{"op":"uncosmetic","id":"outfit-midas"}
{"op":"quest","quest":{"id":"quest-quests-search-5-chests-…","title":"Search 5 chests","group":"Quests","have":2,"want":5,"xp":5000,"updated_at":1796258548,"source":"scan"}}
{"op":"unquest","id":"quest-quests-search-5-chests-…"}
```

Rules that exist because of specific failures:

- **Append-only.** A bad reading is superseded, never subtracted. Subtraction is
  how counters go negative after a patch.
- **Dedupe on `(match_id, container_id, source)`.** Rescanning the same data must
  add zero rows; a silent double-count is the worst bug a probability tool can
  have.
- **Replay supersedes live for a match**, via one `supersede` record that seals
  the match so no later live row can sneak back in.
- **A cosmetic row is newest-wins, like a pass value.** Re-importing the same id
  corrects its metadata; removing it appends `uncosmetic`, and compaction keeps
  only the rows still in the locker.
- **A pass update never clamps the level to the track.** Lowering a track length
  keeps progress you already earned; the bar caps at 100% and the card says
  `track complete` or `n past the end`.
- **Atomic compaction** writes a temp file, fsyncs, and keeps the old ledger as
  `.bak`. An unreadable ledger restores from the backup rather than resetting to
  zero.
- **Derived once per revision.** The ledger keeps a monotonic revision that moves
  only when a record changes state. The dashboard's totals, sessions, insights,
  pass cards and token chance are cached against it (and against the minute, for
  windows that move with the clock), so a two-second poll serializes cached JSON
  instead of walking 100,000 rows and blocking a chest append behind it.

The in-game quest counter is the oracle: it counts searched normal, rare and
Sprite chests separately. Doubloon keeps `disposition` on every row, so a mismatch
is explainable rather than mysterious — broken chests are counted by the ledger and
not by the quest. The token odds count every chest row, smashed or not: a smashed
chest still drops its contents, so only the quest counter treats them differently.

## The odds

Chests are independent trials. The only honest number is
`P(at least one) = 1 − (1 − p)^n`, computed in log space:

```
P = 1 − exp(Σ nᵢ · ln(1 − p·mᵢ))
```

so a chest opened during a Treasure Hours window is combined with the multiplier
that was actually live at that timestamp, not with today's. The embedded
schedule now carries the confirmed final session — 10× on 5 December, which is
1 in 13,750 — and the season's milestones (login rewards, the finale, the
Twitch drop, the Pirate Shop activation deadline). `doubloon selftest`
checks the 50% point at 1 in 137,500 is 95,307±2 chests, and that the pool
arithmetic reproduces Epic's published 1-in-62 normal week and 1-in-21 Golden Week.

Projections are withheld below 5 chests and 10 minutes of data, and the projection
panel starts at 100 chests rather than at your whole history: "the next N chests"
is a session question.

## Commands

| Command | What it does |
| --- | --- |
| `doubloon --version` | Print the binary version and exit. |
| `doubloon help` / `--help` | Print the command list and exit. |
| `doubloon run` | Live counter + dashboard. `--port`, `--no-overlay`, `--no-open`, `--no-live`, `--window NAME`. |
| `doubloon capture` | Record the game window for N minutes, then write the capture-SDK bundle. `--minutes`, `--interval-ms`, `--dir`, `--window`. |
| `doubloon captures` | Rebuild the bundle from a recorded session. `--dir`, `--out`. |
| `doubloon bench` | Capture/fingerprint/OCR percentiles and the steady-state CPU cost. |
| `doubloon selftest` | Odds identities, catalogue, ledger round-trip, classifier, OCR availability, capture, and a rendered pass screen read end to end. |
| `doubloon where` | Print the data directory and file paths. |

Config and ledger live in `%LOCALAPPDATA%\Doubloon`; set `DOUBLOON_HOME` to
override (portable install, or a scratch ledger for testing).

## Architecture

```
crates/doubloon-core   pure, #![forbid(unsafe_code)], 214 unit tests
  odds.rs              survival functions, ladders, pool arithmetic
  plan.rs              the captain's table: tier pricing, rank, next moves, calendar
  catalog.rs           the 25 cosmetics + 5 gizmos, rates, reachability
  locker.rs            optional cosmetics: kinds, ids, CSV/TSV/JSON import
  ledger.rs            append-only log, dedupe, supersede, compaction
  stats.rs             totals, sessions, session history, the rate gate, hour profile
  vision.rs            normalised ROI, frame fingerprint, change gate, classifier, debounce
  passes.rs            the three tracks and their update invariants
  quests.rs            quest progress: stable ids, scan import, XP remaining
  scan.rs              pass-screen text parser (headings, levels, ratios, evidence)
  screen.rs            whole-screen reading: chest region, quests, cosmetic candidates
  schedule.rs          season windows, milestones and multipliers, as data

crates/doubloon        the Windows shell
  sys.rs               hand-written Win32 FFI (no wrapper crate)
  capture.rs           BitBlt for the live loop, PrintWindow for calibration and scans
  ocr.rs               Windows.Media.Ocr, text and line boxes
  overlay.rs           layered click-through window, GDI text, event-driven paint
  live.rs              the pipeline: capture → gate → OCR → ledger
  server.rs            small HTTP server on 127.0.0.1 with a session path
  study.rs             records the game window over time (frames, OCR, chests)
  capture_cli.rs       `capture` / `captures`: record and fold a session
  api.rs               the JSON the dashboard reads
  captures.rs          session SDK: summary, dataset, fixtures, report, gallery
  assets/              the dashboard (vanilla HTML/CSS/JS, embedded in the binary);
                       plan.js is the Captain's Table, share.js renders the local
                       season card, locker.js the optional Locker tab
```

The core has no Windows in it, which is why the maths, the ledger rules, the
pop-up state machines and the pass-screen parser can be tested without a screen
or a game. `doubloon selftest` goes further: it renders `+600 XP CHEST` and a fake
pass screen with GDI, pushes those pixels through the real OCR engine, and asserts
the classifier and parser produce the right numbers on your machine.

## Privacy

Everything stays on this computer. The dashboard is bound to `127.0.0.1` behind a
random session path; there is no telemetry, no update check, and no network call
other than the loopback page you are reading. There is no account and no cloud.
Locker import and export are local file and paste operations; the tab links to
FNLOCKER.GG for reference but never calls it.

## Limits

- **Live counting is a pace signal.** The label-only OCR fallback can mistake
  all-caps quest copy such as `THE CHEST` for a popup, so a live count can run
  high; the transcript import is the exact path.
- **Replay counts need a transcript.** `doubloon replay` imports exact chests and
  supersedes live rows, and a version 2 transcript can label explicit team
  chests. The bundled decoder still cannot read current builds or infer an
  opener, so automatic squad attribution is not available. Single-player exact
  counts are possible from a transcript; squad counts are only observed floors.
  The format is in [`docs/squad-chests.md`](docs/squad-chests.md).
- **The pop-up classifier is tuned to the English HUD strings** `+N XP CHEST`,
  `… SPRITE CHEST`, `… RARE CHEST`, and to this season's bare `+600XP` toast. A
  localised client, or a chest that awards a different amount, needs a different
  pattern; OCR language can be pinned in `config.json`.
- **The pass parser knows the words it knows.** A localized pass screen will show
  its text and boxes but will not produce a reading; type the level instead.
- **The pass reader has not seen a live Fortnite pass screen.** It is verified on
  rendered text in `selftest` and on a synthetic pass window; a real screen with
  Fortnite's fonts, background and layout is the first test only you can run.
- **The locker has no bundled catalogue.** It tracks the names you give it and
  cannot know what you own. There is no Epic sign-in, no background sync and no
  scraper: a site that requires an account has to be copied by hand.
- **Exclusive fullscreen cannot be captured.** Windowed fullscreen is required.
- **The overlay's pixels have not been photographed here.** Its geometry, fonts
  and click-through styles are exercised, but whether it reads well over your HUD
  is a judgement only you can make in a match.
- **An unsigned overlay is visible to Easy Anti-Cheat.** Epic explicitly declines
  to say whether any third-party tool can get you banned. Replay-only tools have
  the smallest surface; this one reads pixels. That is the trade, stated plainly.

## License

MIT. See [LICENSE](LICENSE).

Doubloon is not affiliated with, endorsed by, or sponsored by Epic Games. Fortnite
is a trademark of Epic Games, Inc.
