# Squad chests: what a replay can and cannot attribute

The explicit half is shipped: a version 2 transcript can label team chests, and
Doubloon shows them as an observed floor. Automatic attribution from a decoded
replay is not shipped. The live screen cannot see a teammate's chest, and the
bundled decoder cannot read the current build.

## The short version

- **Live screen: impossible.** The `+600XP` toast is the local player's XP.
  The in-game Treasure Hunt counter is personal too; only the opener gets
  progress. The label-only fallback can misread quest copy, but it cannot
  recover a teammate's chest.
- **Replay: partial, but useful.** A replay contains chest actors that were
  network-relevant to the recorder. `SearchingPawn` names the opener, so a
  nearby teammate's chest can be attributed. A chest opened far away is not in
  the file at all, so every teammate total is a floor (`≥`), not an exact count.
- **Duration alone cannot turn that floor into a total.** The replay covers the
  whole match; the missing chests are missing because of distance, not because
  recording stopped. Dividing by match duration is a rate, not a correction.

## What is shipped

- **Transcript version 2** adds an optional `players` roster and a `player` id
  on each chest. Version 1 still means "the recorder opened everything".
- **Producer shortcut:** `--team-times 4:15@Duo,6:02@Duo` adds team chests and
  emits the roster automatically.
- **Ledger:** team rows store `player_id: "team:<name>"`; known non-squad
  players store `other:<name>`; a v2 chest with no named opener stores
  `unknown`. None of them is personal.
- **Statistics:** `Totals` and sessions ignore non-personal rows. `TeamSummary`
  counts only goal-mode `team:` rows from replay evidence and groups them by
  player.
- **UI:** the Session tab shows observed battle-royale team chests with the
  `≥` caveat, plus the by-player breakdown. The per-import receipt counts team
  rows in every game mode. They never enter the token odds, quest count or
  personal history.
- **Safety:** a version 1 transcript cannot carry a roster or opener; a corrected
  re-import replaces the old replay rows instead of silently keeping them; an
  empty or team-only transcript that would remove existing personal rows is
  refused unless the user forces it.

## What the parser already gives us

The bundled `fortnite-replay-parser` 1.4.8 exposes chest state in
`mapData.chests`:

| Field | Use |
| --- | --- |
| `chestId` | The static actor id; unique per chest in a match. |
| `SearchingPawn` | The pawn that searched the chest. Resolve it to a player. |
| `bAlreadySearched` | Distinguishes a searched chest from one that was only smashed. |
| `ReplicatedLootTier` | Raw loot-tier value; a type mapping is still needed. |
| `ReplicatedMovement.location` | The chest's world position, useful for broken-chest ownership. |
| `destroyed` | Set when the actor despawns; not proof by itself that it was smashed. |

Two gaps matter:

1. **No time on the chest.** `handleChests.js` receives `timeSeconds` but keeps
   only the final object. `mapData.chests` therefore cannot say when the search
   happened. The despawn handler has the same gap: it sets `destroyed` but
   discards its `timeSeconds`.
2. **No team on the player.** The exported FortPlayerState fields include the
   player id, unique id, private name and bot flag, but not a team index. The
   parser can tell you *who* opened a chest, but not whether that player was on
   your squad.

The open-source [Chest Tracker](https://github.com/Inceptofn/Fortnite-Chest-Tracker)
describes patching its parser to keep the search/despawn timestamps and
resolving `SearchingPawn` through the actor → pawn → player-state chain. The
same chain is already used for inventory ownership in `handleInventory.js`.
Doubloon would need a small upstream patch (or a maintained local fork) to do
it in JavaScript; the installed 1.4.8 source does not keep those timestamps.

## Attribution pipeline

1. **Patch the parser to emit search events.** On the first transition of a
   chest's `SearchingPawn` from zero to a pawn, record
   `{ chestId, timeSeconds, searchingPawn }`. On despawn, record
   `{ chestId, timeSeconds, destroyed }`. Keep the final `mapData.chests` for
   compatibility.
2. **Resolve the opener.** Use `actorToChannel[searchingPawn]`, then
   `pawnChannelToStateChannel`, then `players[stateChannel]`; this is the same
   path inventory uses. Emit the stable player id and display name, not the
   transient pawn actor.
3. **Resolve "me".** Prefer replay metadata that identifies the recorder; fall
   back to an explicit `--player <name>` argument. Never guess "me" from the
   player with the most chests.
4. **Resolve the squad.** Export a real team field if the build has one, or
   accept a roster of names in the app. Without either, label other openers as
   "other player", not "teammate".
5. **Drop unknowns.** A chest with no opener stays unattributed. It still counts
   as an observed chest, but it must not be assigned to "me" by default.

### Broken chests

A smashed chest usually has no `SearchingPawn`; it despawns because it was
destroyed. `destroyed && !bAlreadySearched` is the first test, but a despawn can
also be map cleanup, so it is not sufficient on its own. The community tracker
attributes a searcher-less destroyed chest to the player within roughly 4.5 m of
the loot it spawned. A safer version for Doubloon is to require both the despawn
and a nearby player or loot actor; otherwise report it as `broken` with an
unknown opener.

The ledger already counts a broken chest in every opened total and excludes it
from the quest counter. Attribution does not change that rule.

## Transcript version 2

Version 1 remains valid and means "the recorder opened everything". A version 2
transcript adds the opener and a roster with exactly one `self: true` player:

```json
{
  "version": 2,
  "match_id": "replay-2026-12-03T21-14-52Z",
  "started_at": 1796342092,
  "duration": 812.5,
  "complete": true,
  "player": "me",
  "players": [
    { "id": "p1", "name": "me", "self": true },
    { "id": "p2", "name": "Duo", "team": true }
  ],
  "chests": [
    { "time": 149.0, "actor": "Tiered_Chest_Athena_12", "kind": "normal", "player": "p1" },
    { "time": 331.0, "actor": "Tiered_Chest_Athena_37", "kind": "sprite", "player": "p2" },
    { "time": 410.0, "actor": "Tiered_Chest_Athena_51", "kind": "normal", "disposition": "broken" }
  ]
}
```

Validation rules:

- `player`, when present, must be an id in `players`.
- Exactly one player may be `self: true`; otherwise the transcript is rejected.
- A missing `player` is unknown, not "me", in version 2. In version 1 it is the
  recorder. The converter writes `player: "me"` on personal rows because its
  roster already names the recorder.
- Re-importing the same match supersedes the old rows, so a corrected opener is
  written as a correction rather than a duplicate.

## Ledger and statistics

`ChestEvent.player_id` is the attribution key. The import writes:

- `"me"` for the recorder's chests (and legacy rows with no opener);
- `"team:<label>"` for an observed squadmate;
- `"other:<label>"` for a known non-squadmate;
- `"unknown"` for a version 2 chest whose opener the producer did not name.

The match id and actor-derived container id are unchanged. Every personal
surface filters to `"me"` / legacy `None`:

- token odds and the Treasure Hunt collection;
- today, week, streaks, charts, session count and current-match card;
- personal quest progress and the daily goal.

A separate match report shows observed team rows, and the Session tab shows the
by-player breakdown:

```text
You 12 · Duo 8 observed · squad observed 8 (≥)
```

Never add a teammate's chest to the personal token odds. The token is shared
when a squadmate finds it, but the personal chest count is not.

## Estimation, if it is ever shown

Use observed **proximity time**, not replay duration:

```text
estimate = observed_teammate_chests × teammate_alive_seconds
           / teammate_visible_seconds
```

`visible_seconds` is the time the teammate was alive and within the replay's
network-relevancy range of the recorder. This is the honest version of the
"screen time divided by time you cannot see" idea: the denominator is the
window in which the replay could have seen the chests, not the whole match.

It is still an estimate:

- it assumes the teammate loots at the same rate while visible and unseen;
- it needs a position track, which the parser does not currently export;
- it should be shown only when `visible_seconds` is large enough to mean
  something, and always next to the observed floor.

Do not use `observed / duration`: it assumes 100% visibility and just returns
the observed count. Do not use a ratio to your own total either: your own chests
are all visible to your replay, so that ratio collapses to the observed count.

## Suggested order

1. **Unblock replay decoding** for the current build. Everything else is
   untestable until a real replay parses.
2. **Patch the parser** for search/despawn timestamps and opener resolution;
   add a golden fixture from one known match, then let the producer fill the
   shipped version 2 roster instead of asking for `--team-times`.
3. **Add team identity** (real team field or a user-entered roster). Until then,
   label unknown openers as "other player".
4. **Only then** add the proximity-time estimate, behind an explicit label.

## Other follow-ups worth doing

- **Audit label-only false positives.** The December 2026 session counted
  `THE CHEST` from a quest card six times. A candidate fix is to require a
  chest-type first word when no XP is present, with split-line coverage; it is
  not shipped because calibration and live counting share the label path and a
  narrow filter would also affect setup. Split those policies first, then keep
  a fixture from that capture.
- **Audit the two-toast allowance.** It exists for back-to-back own toasts and
  split OCR readings, not for teammate pop-ups; the comment and README now say
  that. A frame with four unrelated `+600XP` lines is probably a summary screen,
  not four chests.
- **Keep mode and version gates.** A v2 transcript from an unsupported replay
  build should fail closed, not partially import half a squad.
