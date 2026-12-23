// Writes the parameters of each kind for the tool: node bins.js OUT_DIR TIME [BEAT]
const fs = require('fs'), c = require('./core.js');
const [out, time = '120', beat = '0.55'] = process.argv.slice(2);
fs.mkdirSync(out, { recursive: true });
// A colorful made-up cover: teal, coral, violet, sand.
const n = 40, px = new Uint8Array(n * n * 4);
for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
  const a = Math.hypot(x - 28, y - 12) < 9, b = y > 26 + 4 * Math.sin(x / 6);
  px.set([...(a ? [255, 176, 88] : b ? [226, 74, 92] : x + y < 34 ? [30, 128, 150] : [104, 66, 180]), 255], (y * n + x) * 4);
}
const colors = c.picks(px).map(p => c.darkened(p).map(c.byte)), cover = c.coverGrid(px, n, n);
const past = Array.from({ length: 16 }, () => [+beat, +beat * 0.8, +beat * 0.7, 0.3]);
for (const [k, v] of Object.entries(c.KINDS))
  fs.writeFileSync(`${out}/${k}.bin`, Buffer.from(c.pack({ ...v, colors, cover, past, time: +time, level: 1, fade: 0 }).buffer));
const aura = new Float32Array(24);
colors.forEach((q, i) => aura.set([...q, 1], i * 4)); aura.set(past[0], 16); aura.set([+time, 1, 0], 20);
fs.writeFileSync(`${out}/aura.bin`, Buffer.from(aura.buffer));
