# The Captain's Table

**A companion should answer one question before it answers twenty: what is the
best thing to do next, and what is it actually worth?**

Doubloon already counts chests and prices the lottery honestly. The Captain's
Table turns that record into a plan. It is the app's front door for a season
with a hard deadline, and the idea is deliberately small: every recommendation
is a real fact, a real deadline, or a real probability — never a "keep grinding"
nudge with a progress bar drawn over a number that has no memory.

## The idea in one screen

- **A headline that changes with the calendar.** Two days before the finale it
  reads *"Saturday is worth more than any chest."* During a boosted window it
  becomes *"Open chests now."* After the season it stops pretending.
- **One primary move.** Not a list of ten. The table picks the cheapest tier
  that can actually close, or the live window when one exists, and explains why
  in a sentence.
- **The chart.** Five tiers, five different races. Expected chests to finish,
  the chance of finishing before the season closes, and a verdict — *In reach*,
  *A stretch*, *Long shot*, *Lottery*, *Treasure Hours only*. Loading screens
  cost about 621 chests to close five; gold outfits cost about 3.57 million.
  The table says so.
- **One appointment.** The nearest dated thing that pays out for showing up,
  with a live countdown. On 3 Dec 2026 that is Golden Community Day, not a chest.
- **A budget slider.** "What if I open N more chests?" answers for the token
  at today's rate, the token in the best window, any new gold outfit, and the
  cheap tier. The window row counts only the chests that fit in the window. It
  is the same maths as the Odds lab, put where the decision is.
- **Rank and stamps.** A rank (Dockhand → Captain) advances only when a whole
  tier closes, so it cannot be farmed. Stamps are earned from ledger facts:
  first chest, a 7-day streak, a chest opened inside a boosted window.

## Why this shape — the research, as of 3 December 2026

The season is **Chapter 7, Season 5 — Treasure Hunters**, the One Piece
mini-season on Crossbones Isle. It ends with the **Out of Time** finale on
Saturday **5 December 2026**, and Epic is retiring numbered chapters for
**Fortnite Infinite, Season 1** after the event and downtime.

The dates that made the design worth building now:

| Date (UTC) | What happens | Why the app cares |
| --- | --- | --- |
| 5 Dec, 14:00–20:00 | **Golden Community Day** login rewards | Golden Community 'Brella, Gold Streak Wrap, Hope's Rucksack — guaranteed, no chests |
| 5 Dec, 14:00 → 7 Dec, 14:00 | **Golden Jonesy Twitch Drops** | Another guaranteed cosmetic outside the chest pool |
| 5 Dec, 16:20–18:20 | **Final Treasure Hours** | 10× Pirate Shop Access → **1 in 13,750**; **20× Gold Outfits** (10× on top of Golden Week's 2×) → 1 in 78,125 each; 10× Gold Vehicles |
| 5 Dec, 18:20 | **Out of Time doors** | Other playlists close; the last chest window ends |
| 5 Dec, 19:00 | **Out of Time finale** | One random **unowned** Solid Gold Captain outfit + loading screen, for attending |
| 5 Dec, ~20:00 | **Fortnite Infinite S1** | New pass and pool; the current schedule is over |
| 16 Dec, 00:00 | **2026 Pirate Shop activation deadline** | A token must be activated by 15 Dec 21:00 GMT-3; it then makes V-Bucks items free for 14 days |

Two findings changed the plan's behaviour:

1. **The best expected value of the week is attendance, not grinding.** A gold
   outfit is 1 in 1,562,500 per chest. The finale hands one to everyone who
   shows up. No amount of chests can compete with a guarantee, so the table puts
   the appointment above every grind.
2. **Even the best token rate is still a lottery.** At 1 in 13,750, a
   two-hour session of 120 chests is about a 0.87% shot. The 50% point is 9,531
   chests — far more than a two-hour window can produce. Saying that plainly is
   more useful than a bar that fills.

The 1-in-62 normal pool and 1-in-21 Golden Week pool were already modelled in
`catalog.rs`; the final window is now confirmed data in `schedule.rs` (it had
been an unconfirmed placeholder at 1.5× before 2 December). The pool arithmetic
still reproduces Epic's published aggregates in the tests.

## How the plan decides

The planner is `crates/doubloon-core/src/plan.rs`, pure and unit-tested. It
takes facts (chests, rate, owned ids, streak, passes, quests, schedule) and
returns decisions. No clock, file or ledger is read inside it.

**Move order**

1. A live boost window — the only moment "open a chest now" is the best move.
2. The cheapest **reachable** tier — the only goal with a finish line. A
   vehicle or a gold outfit is never the chase, however cheap it looks next to
   the others.
3. An upcoming window — a calendar commitment, not an action.
4. Pass levels, then open quests — XP, which luck does not control.
5. The honest token line, and the daily habit nudge.

Guaranteed appointments are not "moves": you cannot do them now. They get their
own card and a countdown, and the headline changes when one is within 96 hours.

**Attendance is a fact.** "I was there" writes `Record::Attend { id, at }` to the
ledger, and the plan, the appointment card, the timeline card, the calendar and
the stamp grid all read that one record. Undoing it writes `Record::Unattend`. The
endpoint only accepts milestone ids the schedule marks as paying out for
attending (login, Twitch drops, the finale), so the deadline, the launch and the
doors opening cannot be ticked off; a tick is a claim about where you were.

**The maths**

- **Playtime, not uptime.** The budget is `measured chests/hour × the hours you
  actually play`, not `× every hour the season has left`. The measured pace is
  the last week's chests per day divided by the session rate; the boosted
  session is a floor, because the app tells you to attend it. A player who
  plays two hours a day gets a two-hour budget, not a 46-hour one.
- `P(all k items within n) = Π(1 − (1 − pᵢ)ⁿ)`, computed in log space.
- `E[N] = ∫₀^∞ (1 − Π(1 − e^(−pᵢt))) dt`, integrated in log time because the
  rates span six orders of magnitude. For `k` equal rates it reduces to
  `H_k / p`, which the tests pin to 0.2%.
- The token's `P(at least one)` already exists in `odds.rs`; the plan reuses it
  and the schedule multipliers per chest.
- A rate is only used when `stats::rate_trustworthy` says the sample is real:
  five chests over ten minutes. Otherwise the table says "needs a measured
  rate" instead of inventing a projection.

## What shipped with this build

- `plan.rs` with the rank ladder, tier pricing, move ordering, badges and the
  schedule-backed timeline, plus 31 unit tests, including the playtime
  projection, the no-rate state, the finale-after-the-pool case, attendance and
  the server-priced what-if.
- The plan ships its rank ladder and prices the what-if budget
  (`GET /api/whatif?chests=N`), so `plan.js` no longer keeps a second ladder or
  a second copy of the survival formula.
- `schedule.rs` milestones (login, drops, doors, finale, launch, deadline) and
  the confirmed final Treasure Hours multipliers.
- A new **Next move** tab, its own `plan.js` / `plan.css`, a budget slider, an
  `.ics` export at `/api/calendar.ics`, and an attendance button on the
  appointment and on every guaranteed-reward timeline card
  (`POST /api/attendance`).
- **Pirate Shop activation tracking.** Owning the token and activating it are
  separate facts. `Record::ActivateToken` stores the activation wall clock,
  `Record::UnactivateToken` undoes a mistaken entry, and `Plan.activation`
  exposes the 14-day expiry, remaining days, the 2026 deadline and the 2027
  second-window note. `POST /api/token/activate` accepts only the token, refuses
  future dates and dates at/after the published deadline, and the Next move tab
  records a past activation date with an explicit button. The UI never calls
  the shop free before an activation is recorded.
- One more stamp, **In port**: mark all three guaranteed rewards as attended.
- The plan rides in `/api/state`, derived once per ledger revision and minute,
  so the two-second poll does not recompute the integral.

## The incremental roadmap

The point of the table is that it is a place to add judgement, not a one-off
screen. Each phase is small and independent.

### Phase 2 — the last 48 hours (now → 5 Dec)

- **Event checklist with local times.** Shipped: "I was there" on the appointment
  and on the login, drops and finale cards, written as `Record::Attend` in the
  ledger so every surface reads the same tick-off. The "I have the 'Brella"
  checklist half is still open, because it is a claim about an item rather than
  about attendance.
- **Pirate Shop activation.** Shipped: when the token is owned, the Next move tab
  shows an activation card with a date control, the 14-day expiry, what is left
  of the window, and the 2026 deadline. An unactivated token is promoted above
  the chest grind (but below a live guaranteed event), because activation is
  guaranteed value rather than another roll. An expired or missed window points
  to a second activation in 2027 without inventing a date. The app records what
  the player says happened; it cannot observe the game's activation state, and
  it never claims the shop is free until a date is recorded.
- **A share card.** Shipped: the header action renders rank, personal chests,
  today/week, token chance and set progress to a local 1200×630 PNG. There is no
  account, upload or network call; it is a Canvas surface, not a screenshot.
- **Squad chest attribution.** A chest a squadmate opens is still loot for the
  squad, and Epic's rates count unowned treasure for the squad. The shipped
  half is explicit: a version 2 transcript can label team chests, the ledger
  stores `team:<player>`, and the Session tab shows them as observed (`≥`)
  without touching personal totals or token odds. The live screen still cannot
  see them, and the decoder still cannot infer them from the current build.
  Duration cannot fill the gap: replay time is not a visibility window, so
  observed teammate chests / duration is a rate, not an estimate of the unseen
  ones. An honest estimate would need a proximity-time window or an explicit
  squad total and must be labelled as such. The concrete plan is in
  [`squad-chests.md`](squad-chests.md).

### Phase 3 — Infinite Season 1 rollover

- **A season pack, not a code change.** `schedule.json` already overrides dates
  and multipliers. Add a `pool` block so a new season's categories, rates and
  set size can ship as data; the planner's maths already takes rates as input.
- **New pass tracks.** Pass lengths and XP curves change every season; the
  existing editable targets are the right escape hatch, but a season pack can
  pre-fill them.
- **A "first week" plan.** New-season pools usually have generous early tiers.
  The same cheapest-tier logic applies with no new model.

### Phase 4 — a better record

- **Replay decoding.** The README already says this is blocked on an Oodle
  parser. The moment one works, the plan's chest rate becomes exact per match
  instead of a live estimate, and the supersede path is already in the ledger.
- **A share card.** Shipped: rank, personal chests, today/week, token chance and
  set progress rendered as a local PNG. No account, no upload.
- **Loadout goals.** "Get the pickaxe that matches this outfit" is a real goal
  with a real rate; the locker already has the owned names.

### Phase 5 — coaching, not cheerleading

- **Quest-to-pass routing.** Given open quests and pass levels, compute which
  quest line buys the most level progress per minute.
- **A weekly review.** Shipped as a ledger recap: this week versus the previous
  seven days, active days, best day on record, recent sessions and observed team
  chests. The harder half — which moves were taken, which windows were missed,
  and how the projection compared with the result — still needs plan snapshots
  stored over time, so it stays open rather than being faked from history.

## Limits, stated in the app too

- The plan cannot see the game's quest or pass screens unless they are read;
  it works from what the ledger and the schedule know.
- A schedule is data, and data can be wrong or late. Unconfirmed milestones say
  so, and the source of the schedule is shown in the API.
- Rate × measured playtime is a projection, not a promise. The table never
  draws a progress bar for the token, and it will not call a lottery a target.
- A pool week with no multiplier (Golden Week) still appears on the timeline
  as "Pool open": the set is open even though no rate is boosted.
- The `.ics` is chronological, folds every line to 75 octets and stamps the
  file's generation time, so strict calendar clients accept it.

## Sources (checked 3 December 2026)

- Epic's in-game news and [@Fortnite, 2 Dec 2026](https://x.com/Fortnite/status/2127961681892708470):
  final Treasure Hours at 16:20–18:20 UTC; 10× Pirate Shop Access, 20× Gold
  Outfits (10× with the 2× Golden Week boost), 10× Gold Vehicles.
- [Timesaver, updated 2 Dec](https://timesaver.gg/blog/fortnite-treasure-hours):
  the single final window, the 1-in-78,125 outfit rate, and the finale opening
  as the window closes.
- [Keengamer, 2 Dec](https://www.keengamer.com/articles/news/fortnite-players-can-farm-pirate-tokens-faster-with-new-10x-drop-rate-boost/):
  token 1 in 13,750; any of five outfits 1 in 15,625; vehicle 1 in 781.
- [Vice, 2 Dec](https://www.vice.com/en/article/fortnite-final-treasure-hours-start-time-december-5):
  the same rates and the Golden Week stack.
- [Fortnite.gg news](https://fortnite.gg/news/patchnotes): Epic's news tile,
  including the 20× Gold Outfits line.
- [u7buy, 25 Nov](https://www.u7buy.com/blog/fortnite-gold-skins/): Golden Week
  timeline and the 20× final rate.

The base rates (1 in 137,500 per token, 1 in 1,562,500 per specific outfit,
1 in 7,813 per vehicle) are Epic's published odds and were already in
`catalog.rs`. Everything else here is arithmetic on them.
