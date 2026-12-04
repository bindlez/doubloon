// Try parser settings that might avoid the net-field path that fails on this build.
import fs from 'node:fs';
import parseReplay from 'fortnite-replay-parser';

const file = process.argv[2];
const buffer = fs.readFileSync(file);

const configs: Array<[string, any]> = [
  ['default', {}],
  ['parseLevel 1', { parseLevel: 1 }],
  ['checkpoints', { useCheckpoints: true }],
  ['checkpoints + level 1', { useCheckpoints: true, parseLevel: 1 }],
  ['events only', { parseEvents: true }],
  ['no checkpoints + level 5', { useCheckpoints: false, parseLevel: 5 }],
];

for (const [label, config] of configs) {
  const started = Date.now();
  try {
    const replay: any = await parseReplay(buffer, config);
    const chests = replay.mapData?.chests ?? [];
    console.log(`OK   ${label}: chests ${chests.length}, despawned ${chests.filter((c: any) => c.destroyed).length}, events ${(replay.events ?? []).length}, ${Date.now() - started}ms`);
  } catch (err: any) {
    console.log(`FAIL ${label}: ${String(err?.message ?? err).slice(0, 70)} (${Date.now() - started}ms)`);
  }
}
