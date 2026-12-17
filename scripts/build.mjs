import { execFileSync } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

if (process.platform !== 'linux' || process.arch !== 'x64' || !process.report.getReport().header.glibcVersionRuntime) {
  throw new Error('Build the package on x86_64 Linux with glibc.');
}
const root = fileURLToPath(new URL('../', import.meta.url));
const target = 'x86_64-unknown-linux-gnu';
execFileSync('cargo', ['build', '--locked', '--release', '--target', target, '--target-dir', 'target'], { cwd: root, stdio: 'inherit' });
mkdirSync(`${root}native`, { recursive: true });
copyFileSync(`${root}target/${target}/release/particle-paper`, `${root}native/particle-paper`);
chmodSync(`${root}native/particle-paper`, 0o755);
