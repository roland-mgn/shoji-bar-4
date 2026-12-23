// Puts everything of a page into one file: node build.mjs compare | lab
import { readFileSync as read, writeFileSync as write, mkdirSync, readdirSync, existsSync } from 'node:fs';
const page = process.argv[2], here = new URL('.', import.meta.url).pathname;
const shaders = {};
for (const f of readdirSync(here + 'glsl')) {
  const [kind, stage] = f.split('.');
  (shaders[kind] ??= {})[stage] = read(`${here}glsl/${f}`, 'utf8');
}
const strip = s => s.replace(/^'use strict';\n/, '').replace(/^if \(typeof module.*$/m, '');
const parts = page === 'lab' ? ['core', 'pulse', 'settings', 'light', 'drive', 'music', 'covers', 'player', 'island', page] : ['core', 'light', 'drive', 'songs', 'covers', 'player', page];
const js = parts.map(n => `// ---- ${n}.js\n` + strip(read(`${here}src/${n}.js`, 'utf8'))).join('\n');
const css = read(here + 'src/player.css', 'utf8') + read(`${here}src/${page}.css`, 'utf8');
let html = read(`${here}src/${page}.html`, 'utf8');
// Songs the recorder made: songs/*.json, which the page loads by name.
const songs = [], tints = page === 'lab' ? JSON.parse(read(here + 'colors.json', 'utf8')) : {}, begins = page === 'lab' ? JSON.parse(read(here + 'begins.json', 'utf8')) : {};
if (page === 'lab') for (const line of read(here + 'songs.txt', 'utf8').trim().split('\n')) {
  const [id, name] = line.split('\t'), cut = name.lastIndexOf(' - ');
  if (existsSync(`${here}songs/s_${id}.json`)) songs.push({ id, file: `songs/s_${id}.json`, name: name.slice(0, cut), by: name.slice(cut + 3), begins: begins[id] || 0, ...tints[id] });
}
const safe = v => JSON.stringify(v).replace(/</g, '\\u003c');
html = html.replace('/*CSS*/', () => css).replace('/*JS*/', () => `'use strict';\nconst SHADERS = ${safe(shaders)};\nconst SONGS = ${safe(songs)};\n${js}`);
mkdirSync(here + 'out', { recursive: true });
write(`${here}out/${page}.html`, html);
console.log(page, Math.round(html.length / 1024) + ' KB');
