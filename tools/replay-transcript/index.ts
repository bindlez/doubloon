#!/usr/bin/env bun
/**
 * Turn a Fortnite `.replay` into a Doubloon transcript.
 *
 * Epic's container is Oodle-compressed and its net-field layout changes with
 * every game build. The community parser (`fortnite-replay-parser`, 1.4.8 — the
 * newest) cannot read the current build: every replay on this machine fails in
 * its net-field reader with "Too much was read". `--check` reports whether your
 * build is readable yet; it is the only part of this tool that needs the parser.
 *
 * So the chest *times* come from the replay's own playback clock, which you read
 * off the timeline while watching the replay. Everything around them this tool
 * computes: the match start (Fortnite writes the local start time into the file
 * name), the match id, the transcript version, and the live match this replay
 * replaces. That is the difference between a transcript the importer can act on
 * and a JSON file you have to hand-edit.
 *
 *   bun run tools/replay-transcript/index.ts \
 *     "UnsavedReplay-2026.12.02-19.14.52.replay" \
 *     --times 2:29,5:31:normal,6:42:sprite --complete \
 *     --live-match live-2026-12-03T00:17:21Z
 *
 * Times are seconds (`149`) or a clock (`2:29`, `1:02:29`), optionally followed
 * by a kind (`:normal`, `:rare`, `:sprite`, `:unknown`) and/or `:broken`. A
 * smashed chest is still an opened chest: it keeps its type and is counted in
 * the total, while remaining apart from the in-game quest counter. Duration
 * defaults to the last chest plus a minute; pass `--duration 812` to be exact.
 * The tool cannot know that you watched every chest, so it refuses to write a
 * transcript until you pass `--complete` as that attestation.
 *
 * `--team-times 4:15@Duo,6:02@Duo` marks chests opened by a squadmate. The
 * roster is emitted as version 2, and the importer keeps those rows out of the
 * personal totals and token odds.
 *
 * `--game-mode br|reload|blitz` stamps which mode the match was. Reload and
 * Blitz chests are counted in their own counters, never in the battle-royale
 * total, so a match stamped with the wrong mode lands in the wrong place; the
 * transcript is the strongest evidence the tracker gets.
 */
import fs from 'node:fs';
import path from 'node:path';

const KINDS = new Set(['normal', 'rare', 'sprite', 'unknown']);
const GAME_MODES = new Set(['br', 'reload', 'blitz']);

type Chest = {
  time: number;
  actor: null;
  kind: string;
  disposition?: 'broken';
  player?: string;
};

function fail(message: string): never {
  console.error(`replay-transcript: ${message}`);
  process.exit(2);
}

function parseArgs(argv: string[]) {
  const opts: Record<string, string> = {};
  const positional: string[] = [];
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (!arg.startsWith('--')) {
      positional.push(arg);
      continue;
    }
    const name = arg.slice(2);
    const value = argv[i + 1] && !argv[i + 1].startsWith('--') ? argv[++i] : 'true';
    opts[name] = value;
  }
  if (positional.length !== 1) {
    fail('name one replay file, e.g. "UnsavedReplay-2026.12.02-19.14.52.replay"');
  }
  return { file: positional[0], opts };
}

/** `2:29` or `1:02:29` or `149` into seconds. */
function clock(text: string): number {
  const trimmed = text.trim();
  if (!trimmed) fail('empty time');
  const parts = trimmed.split(':');
  if (parts.length > 3) fail(`not a clock: ${trimmed}`);
  const numbers = parts.map((p) => Number(p));
  if (numbers.some((n) => !Number.isFinite(n) || n < 0)) fail(`not a clock: ${trimmed}`);
  return numbers.reduce((total, n) => total * 60 + n, 0);
}

function chestsFrom(spec: string | undefined, team = false): Chest[] {
  if (!spec) return [];
  return spec
    .split(',')
    .map((entry) => entry.trim())
    .filter(Boolean)
    .map((original) => {
      // Team entries use `time@player`; a name can contain spaces, not `@`.
      let entry = original;
      let player: string | undefined;
      if (team) {
        const at = entry.lastIndexOf('@');
        if (at <= 0 || at === entry.length - 1) {
          fail(`team time needs @player: \"${original}\"`);
        }
        player = entry.slice(at + 1).trim();
        entry = entry.slice(0, at).trim();
        if (!player) fail(`team time needs a player: \"${original}\"`);
      }
      // `2:29`, `2:29:sprite`, `2:29:broken`, `2:29:sprite:broken`. The time
      // itself contains colons, so qualifiers are stripped from the right.
      const parts = entry.split(':');
      let disposition: 'broken' | undefined;
      if (parts[parts.length - 1] === 'broken') {
        disposition = 'broken';
        parts.pop();
      }
      let kind = 'normal';
      const possibleKind = parts[parts.length - 1];
      if (KINDS.has(possibleKind)) {
        kind = possibleKind;
        parts.pop();
      }
      const timeText = parts.join(':');
      if (!timeText) fail(`no time in \"${entry}\"`);
      return {
        time: clock(timeText),
        actor: null,
        kind,
        ...(disposition ? { disposition } : {}),
        ...(player ? { player } : {}),
      };
    });
}

/** `UnsavedReplay-2026.12.02-19.14.52.replay` — local time Fortnite started recording. */
function startedAt(file: string): { unix: number; label: string } {
  const name = path.basename(file);
  const match = name.match(/(\d{4})\.(\d{2})\.(\d{2})-(\d{2})\.(\d{2})\.(\d{2})/);
  if (!match) fail(`no start time in the file name: ${name}`);
  const [, y, mo, d, h, mi, s] = match.map(Number) as unknown as number[];
  const local = new Date(y, mo - 1, d, h, mi, s);
  if (Number.isNaN(local.getTime())) fail(`the file name time is not a date: ${name}`);
  return { unix: Math.floor(local.getTime() / 1000), label: local.toISOString() };
}

async function check(file: string) {
  let parseReplay: any;
  try {
    parseReplay = (await import('fortnite-replay-parser')).default;
  } catch {
    fail('the parser is not installed; run `bun install` in tools/replay-transcript');
  }
  try {
    const replay: any = await parseReplay(fs.readFileSync(file), { useCheckpoints: true });
    const chests = replay.mapData?.chests ?? [];
    console.log(
      `readable: ${chests.length} chest actor(s), ${chests.filter((c: any) => c.destroyed).length} despawned`,
    );
    console.log('the parser can read this build — a decoded transcript is now possible');
  } catch (err: any) {
    console.log(`not readable by this parser: ${String(err?.message ?? err).slice(0, 120)}`);
    console.log('give the chest times from the replay timeline with --times');
  }
}

const { file, opts } = parseArgs(process.argv.slice(2));
if (!fs.existsSync(file)) fail(`no such file: ${file}`);
if (opts.check) {
  await check(file);
  process.exit(0);
}
if (opts.complete !== 'true') {
  fail(
    'manual times cannot prove the replay was read to the end; only pass --complete after watching the whole replay',
  );
}

const chests = [...chestsFrom(opts.times), ...chestsFrom(opts['team-times'], true)].sort(
  (a, b) => a.time - b.time,
);
const seen = new Set<number>();
for (const chest of chests) {
  if (seen.has(chest.time)) fail(`two chests at ${chest.time}s; give each its own moment`);
  seen.add(chest.time);
}
if (chests.length === 0 && !opts.empty) {
  fail(
    'no chests given; pass --times 2:29,5:31 or --team-times 4:15@Duo (or --empty for a match with none)',
  );
}
const teamPlayers = [...new Set(chests.flatMap((c) => (c.player ? [c.player] : [])))];
if (teamPlayers.includes('me')) {
  fail('a team player cannot be named "me"; use a different label');
}
const version = teamPlayers.length ? 2 : 1;
const players = teamPlayers.length
  ? [
      { id: 'me', name: opts.player ?? 'me', self: true },
      ...teamPlayers.map((name) => ({ id: name, name, team: true })),
    ]
  : undefined;
// A version 2 chest must name its opener: name the personal ones explicitly so
// a missing `player` cannot be mistaken for the recorder by a later producer.
const writtenChests =
  version === 2 ? chests.map((c) => ({ ...c, player: c.player ?? 'me' })) : chests;
const start = startedAt(file);
const last = chests.length ? chests[chests.length - 1].time : 0;
const duration = opts.duration ? Number(opts.duration) : Math.ceil(last + 60);
if (!Number.isFinite(duration) || duration <= 0) fail('--duration must be a positive number of seconds');
if (last > duration) fail(`a chest at ${last}s is past the ${duration}s duration`);

const gameMode = (opts['game-mode'] ?? 'br').toLowerCase();
if (!GAME_MODES.has(gameMode)) fail('--game-mode must be br, reload or blitz');
const matchId = `replay-${start.label.replace(/[:.]/g, '-')}`;
const transcript = {
  version,
  match_id: matchId,
  started_at: start.unix,
  duration,
  player: opts.player ?? 'me',
  ...(players ? { players } : {}),
  ...(opts.mode ? { mode: opts.mode } : {}),
  game_mode: gameMode,
  source: `timeline times from ${path.basename(file)}`,
  complete: true,
  ...(opts['live-match'] ? { live_match_id: opts['live-match'] } : {}),
  chests: writtenChests,
};

const out = opts.out ?? `${file}.transcript.json`;
fs.writeFileSync(out, `${JSON.stringify(transcript, null, 2)}\n`);
console.log(`${out}`);
console.log(
  `  ${timeLabel(start.unix)} · ${duration}s · ${gameMode} · ${chests.length} chest(s) · ${opts['live-match'] ? `replaces ${opts['live-match']}` : 'match picked by clock'}`,
);
console.log(`  doubloon replay "${out}" --dry-run`);

function timeLabel(unix: number) {
  return new Date(unix * 1000).toISOString().slice(0, 19).replace('T', ' ') + 'Z';
}
