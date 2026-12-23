'use strict';
// What the page and the tests share: colors from a cover, sound, the beat, and packing the
// parameters. Ported line by line from the bar's aura.rs and spectrum.rs, in 64-bit numbers.

const LIGHTEST = 0.135;
const lin = v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
const luminance = c => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
const colorful = c => Math.max(...c) - Math.min(...c);
const byte = v => Math.round(Math.min(1, Math.max(0, v)) * 255) / 255;
function darkened(c, lightest = LIGHTEST) {
  c = [...c];
  while (luminance(c) > lightest) c = c.map(v => v * 0.94);
  return c;
}

/** `picks` in aura.rs: four colors that cover much of the picture and differ. RGBA bytes. */
function picks(px) {
  const bins = new Map();
  for (let i = 0; i < px.length; i += 4) {
    if (px[i + 3] <= 127) continue;
    const c = [px[i] / 255, px[i + 1] / 255, px[i + 2] / 255];
    const k = c.reduce((k, v) => (k << 4) | Math.min(15, Math.floor(v * 15.99)), 0);
    const b = bins.get(k) || { n: 0, sum: [0, 0, 0] };
    b.n++; c.forEach((v, j) => b.sum[j] += v); bins.set(k, b);
  }
  const colors = [...bins.keys()].sort((a, b) => a - b).map(k => {
    const b = bins.get(k), c = b.sum.map(s => s / b.n);
    return [c, Math.sqrt(b.n) * (0.12 + colorful(c))];
  });
  const out = [];
  while (out.length < 4) {
    let best = null;
    for (const [c, w] of colors) {
      const apart = Math.min(1, ...out.map(o => Math.hypot(o[0] - c[0], o[1] - c[1], o[2] - c[2])));
      const s = w * Math.min(1, apart / 0.35);
      if (!best || s >= best[1]) best = [c, s];
    }
    if (best && best[1] > 0.02) out.push(best[0]);
    else { const c = out[0] || [0.35, 0.4, 0.5]; out.push(c.map(v => v * (1 - 0.22 * out.length))); }
  }
  return out;
}

/** The cover as 5 x 5 colors: the average of each part, a little stronger, and dark enough. */
function coverGrid(px, w, h) {
  const out = [];
  for (let gy = 0; gy < 5; gy++) for (let gx = 0; gx < 5; gx++) {
    let s = [0, 0, 0], n = 0;
    for (let y = Math.floor(gy * h / 5); y < Math.floor((gy + 1) * h / 5); y++)
      for (let x = Math.floor(gx * w / 5); x < Math.floor((gx + 1) * w / 5); x++) {
        const i = (y * w + x) * 4; s[0] += px[i]; s[1] += px[i + 1]; s[2] += px[i + 2]; n++;
      }
    let c = s.map(v => v / n / 255);
    const g = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    c = c.map(v => Math.min(1, Math.max(0, g + (v - g) * 1.35)));
    out.push(darkened(c).map(byte));
  }
  return out;
}

/** `BandAgc` and the smoothing after it in spectrum.rs. One step each 1/60 s. */
class Ear {
  constructor() { this.peak = [0.0012, 0.0012, 0.0012, 0.0012]; this.floor = [0, 0, 0, 0]; this.out = [0, 0, 0, 0]; }
  step(raw) {
    const most = Math.max(...raw);
    for (let i = 0; i < 4; i++) {
      const r = raw[i];
      this.peak[i] = Math.max(this.peak[i] * 0.992, r, most * 0.012, 0.0012);
      this.floor[i] += (r - this.floor[i]) * (r < this.floor[i] ? 0.5 : 0.01);
      const fl = Math.min(this.floor[i], this.peak[i] * 0.55);
      const to = Math.min(1, Math.max(0, (r - fl) / Math.max(this.peak[i] - fl, 1e-6))) ** 0.7;
      this.out[i] += (to - this.out[i]) * (to > this.out[i] ? 0.62 : 0.22);
    }
    return this.out;
  }
}

const REST = 0.3;
/** `Beat` in aura.rs, with its numbers as settings. */
class Beat {
  constructor() { this.usual = 0.5; this.spread = 0.15; this.now = REST; }
  step(heard, dt, s) {
    const near = rate => 1 - Math.exp(-rate * dt);
    this.usual += (heard - this.usual) * near(1.1);
    this.spread += (Math.abs(heard - this.usual) - this.spread) * near(0.8);
    const to = Math.min(1, Math.max(0, REST + (heard - this.usual) / (2 * this.spread + s.quiet)));
    this.now += (to - this.now) * near(to > this.now ? s.attack : s.release);
  }
}

const LAYOUT = [
  ['colors', 4, 4], ['cover', 4, 25], ['past', 4, 16], ['share', 4, 1],
  ...['time', 'level', 'fade', 'lights', 'size', 'vary', 'grow', 'bright', 'pulse', 'own', 'travel',
    'life', 'drift', 'soft', 'uneven', 'stretch', 'strength', 'blend', 'text', 'grain', 'density', 'glow'].map(n => [n, 1, 1])];
const FLOATS = Math.ceil(LAYOUT.reduce((n, f) => n + f[1] * f[2], 0) / 4) * 4;
function pack(p, out = new Float32Array(FLOATS)) {
  let at = 0;
  for (const [name, n, times] of LAYOUT) {
    if (n === 1) out[at++] = p[name];
    else if (times === 1) for (let j = 0; j < 4; j++) out[at++] = p[name][j];
    else for (let i = 0; i < times; i++) for (let j = 0; j < 4; j++) out[at++] = p[name][i][j] ?? 1;
  }
  return out;
}

const NOW = {
  kind: 'lamps', lights: 5, size: 0.6, vary: 0.16, grow: 0.1, bright: 0.52, pulse: 0.4,
  share: [1, 0, 0, 0], own: 0.75, travel: 0, life: 11, drift: 0.85, soft: 0.45, uneven: 0.05,
  stretch: 0, strength: 1, blend: 0, text: 0, grain: 1.5, density: 1.6, glow: 0,
  speed: 1, attack: 12, release: 3.6, quiet: 0.08, fps: 30,
};
const KINDS = {
  lamps: { ...NOW },
  cover: { ...NOW, kind: 'cover', lights: 4, size: 0.7, grow: 0.12, bright: 0.34, pulse: 0.5, share: [1, 0.5, 0.3, 0], own: 0.5, life: 14, drift: 1, soft: 0.6, uneven: 0.05, stretch: 0.5, blend: 1, text: 0.2 },
  veil: { ...NOW, kind: 'veil', lights: 4, size: 0.7, grow: 0.16, bright: 0.4, pulse: 0.5, share: [1, 0.5, 0.3, 0], own: 0.5, life: 9, drift: 0.5, soft: 0.6, stretch: 0.4, blend: 1, text: 0.2 },
  field: { ...NOW, kind: 'field', lights: 6, size: 0.6, grow: 0.12, bright: 0.3, pulse: 0.5, share: [1, 0.5, 0.3, 0], own: 0.6, life: 14, drift: 0.8, soft: 0.6, stretch: 0.6, blend: 1, text: 0.2 },
  water: { ...NOW, kind: 'water', lights: 3, size: 0.8, grow: 0.1, bright: 0.34, pulse: 0.45, share: [1, 0.5, 0.3, 0], own: 0.5, life: 16, drift: 0.6, soft: 0.8, stretch: 0.4, blend: 1, text: 0.2 },
};

if (typeof module !== 'undefined') module.exports = { LIGHTEST, darkened, picks, coverGrid, Ear, Beat, REST, LAYOUT, FLOATS, pack, NOW, KINDS, luminance, byte };
