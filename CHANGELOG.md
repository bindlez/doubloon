# Changelog

## 1.0.0 — 2026-12-04

The Treasure Hunters release. A complete local companion: read the screen,
keep the ledger, price the plan, correct the record, and take a season card with
you.

This release is scoped to the Treasure Hunters event. Post-event work tracked in
[`docs/captains-table.md`](docs/captains-table.md) — season rollover, loadout
goals, quest-to-pass routing, the deeper plan-history review and automatic replay
decoding — is not claimed as shipped here.

### Captain's Table

- Five-tier pricing with expected chests, chance before the close, and an
  honest lottery line for the token.
- One primary move, a dated calendar, a budget slider priced by the server, and
  a rank ladder earned only by closing whole tiers.
- Pirate Shop activation tracking: ownership and activation are separate ledger
  facts. An owned, unactivated token is promoted above the chest grind, with the
  14-day window, the 2026 deadline and the 2027 second window stated without an
  invented date.
- Event attendance, `.ics` export, event stamps and the last-window countdown.

### Record and review

- Live chest counter, Scan tab, passes, quests, locker and the full journal.
- Replay transcripts (version 1 and version 2) with per-chest openers, a validated
  squad roster, personal-versus-team filtering, replay corrections and safety
  guards. Automatic replay decoding remains blocked by the current build's
  parser; the transcript path is ready for a producer.
- Week in review: this week versus the previous seven days, active days, best day
  on record, recent sessions and observed team chests as a separate floor.
- Local 1200×630 share card rendered from the ledger as a PNG. No account, no
  upload, no network.

### Product finish

- Single unsigned Windows binary, no installer, no runtime, no model files.
- Loopback-only dashboard with a random session path, CSRF token and strict
  response headers.
- Release packaging for tagged builds: Windows executable, ZIP, SHA-256 checksum
  and generated release notes.
- Core test suite: 214 unit tests. The live detector still makes no teammate or
  opener attribution; that remains a replay-only capability.

### Known limits

- The bundled `fortnite-replay-parser` 1.4.8 cannot read current builds, so a real
  `.replay` cannot yet be decoded automatically. Manual timeline transcripts and
  the JavaScript producer remain the exact path.
- Live OCR cannot see a squadmate's chest; observed team totals are replay-side
  floors (`≥`), never personal totals or token odds.
- Exclusive fullscreen cannot be captured; use Windowed Fullscreen.
- The overlay's real-game readability has not been photographed here.