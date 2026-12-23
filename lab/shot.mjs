// Draws copied settings with the bar's own engine:
//   node shot.mjs SETTINGS.txt OUT.png [cover 0-4 as "r g b" x 4 | -] [seconds] [beat]
import { readFileSync as read, writeFileSync as write } from 'node:fs';
import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
const need = createRequire(import.meta.url), core = need('./src/core.js'); globalThis.NOW = core.NOW; globalThis.KINDS = core.KINDS; globalThis.REST = core.REST;
const { fromText, resolve } = need('./src/settings.js'), here = new URL('.', import.meta.url).pathname;
const [file, out, , time = '61', beat = '0.55'] = process.argv.slice(2), got = fromText(read(file, 'utf8'));
if (got.error) { console.error(got.error); process.exit(1); }
// The colorful cover's colors, unless others are given.
const [r, g, b, o] = [[0.89, 0.29, 0.36], [0.12, 0.5, 0.59], [1, 0.69, 0.35], [0.41, 0.26, 0.71]], colors = [r, b, o, g].map(c => core.darkened(c));
const grid = Array.from({ length: 25 }, (_, i) => core.darkened(i > 14 ? r : i % 5 > 2 ? b : i % 5 + Math.floor(i / 5) < 3 ? g : o)), bt = +beat;
const data = core.pack({ ...resolve(got.s), colors, cover: grid, past: Array.from({ length: 16 }, () => [bt, bt * 0.8, bt * 0.7, 0.3]), time: +time, level: 1, fade: 0 });
write(out + '.bin', Buffer.from(data.buffer));
execFileSync(here + '../target/player-lab/debug/player-lab-tool', ['shot', got.s.kind, out + '.bin', '627', '272', '1.6', out], { stdio: 'inherit' });
console.log(`${got.name}: ${out}`);
