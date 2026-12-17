import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('../bin/particular.mjs', import.meta.url));
test('unsupported sessions, bad controls and offline edits give useful errors without saving state', t => {
  const dir = mkdtempSync(join(tmpdir(), 'particular-cli-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const env = { ...process.env, WAYLAND_DISPLAY: '', WAYLAND_SOCKET: '', XDG_RUNTIME_DIR: dir, XDG_CONFIG_HOME: dir };
  for (const [args, expected] of [
    [['start'], /Wayland display/],
    [['control', '--speed', 'nan'], /number from 0 to 2/],
    [['control', '--mode', 'rest'], /Unexpected option/],
    [['control', '--matrix', 'red', 'invalid', '0'], /Choose families/],
    [['control', '--speed', '0.5'], /No running wallpaper/],
    [['scene', 'save', '../outside'], /lowercase letters/],
    [['scene', 'load'], /Usage:/],
  ]) {
    const result = spawnSync(process.execPath, [cli, ...args], { env, encoding: 'utf8' });
    assert.equal(result.status, 1);
    assert.match(result.stderr, expected);
  }
  assert.equal(existsSync(join(dir, 'particular/state.json')), false);
});
