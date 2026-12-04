import { describe, expect, test } from 'bun:test';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const tool = path.join(import.meta.dir, 'index.ts');

function run(
  times: string,
  complete = true,
  teamTimes = '',
  name = 'UnsavedReplay-2026.12.04-21.00.00.replay',
) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'replay-transcript-'));
  const replay = path.join(dir, name);
  const out = path.join(dir, 'transcript.json');
  fs.writeFileSync(replay, '');
  try {
    const result = Bun.spawnSync({
      cmd: [
        process.execPath,
        'run',
        tool,
        replay,
        '--times',
        times,
        ...(teamTimes ? ['--team-times', teamTimes] : []),
        '--duration',
        '600',
        ...(complete ? ['--complete'] : []),
        '--out',
        out,
      ],
      cwd: import.meta.dir,
      stdout: 'pipe',
      stderr: 'pipe',
    });
    return {
      status: result.exitCode,
      stderr: result.stderr.toString(),
      transcript: result.exitCode === 0 ? JSON.parse(fs.readFileSync(out, 'utf8')) : null,
    };
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

describe('--times', () => {
  test('carries a broken disposition and keeps kinds independent', () => {
    const result = run('2:29,4:15:sprite,6:00:broken,8:00:sprite:broken');
    expect(result.status).toBe(0);
    expect(result.transcript.chests).toHaveLength(4);
    expect(result.transcript.chests[1]).toMatchObject({ time: 255, kind: 'sprite' });
    expect(result.transcript.chests[2]).toMatchObject({
      time: 360,
      kind: 'normal',
      disposition: 'broken',
    });
    expect(result.transcript.chests[3]).toMatchObject({
      time: 480,
      kind: 'sprite',
      disposition: 'broken',
    });
  });

  test('rejects two chests at the same moment', () => {
    const result = run('2:29,2:29:broken');
    expect(result.status).toBe(2);
    expect(result.stderr).toContain('two chests at 149s');
  });

  test('refuses to claim completeness without an attestation', () => {
    const result = run('2:29,6:00:broken', false);
    expect(result.status).toBe(2);
    expect(result.stderr).toContain('--complete');
  });

  test('emits a version 2 roster for team chests', () => {
    const result = run('2:29', true, '4:15@Duo');
    expect(result.status).toBe(0);
    expect(result.transcript.version).toBe(2);
    expect(result.transcript.chests[0]).toMatchObject({ time: 149, player: 'me' });
    expect(result.transcript.chests[1]).toMatchObject({ time: 255, player: 'Duo' });
    expect(result.transcript.players).toEqual([
      { id: 'me', name: 'me', self: true },
      { id: 'Duo', name: 'Duo', team: true },
    ]);
  });

  test('requires a player for --team-times', () => {
    const result = run('2:29', true, '4:15');
    expect(result.status).toBe(2);
    expect(result.stderr).toContain('@player');
  });

  test('rejects the recorder name as a team label', () => {
    const result = run('2:29', true, '4:15@me');
    expect(result.status).toBe(2);
    expect(result.stderr).toContain('cannot be named "me"');
  });
});
