'use strict';
// Made-up rhythms, as the bar would hear them: four numbers, 60 times a second.

const RATE = 60;
function madeUp(seconds, hits) {
  const n = Math.round(seconds * RATE), raw = Array.from({ length: n }, () => [0.0004, 0.0004, 0.0003, 0.0002]);
  const put = (t, bands, fall, rise = 0.01, hold = 0) => {
    for (let i = Math.max(0, Math.floor(t * RATE)); i < Math.min(n, (t + rise + hold + fall * 6) * RATE); i++) {
      const d = i / RATE - t, up = Math.min(1, Math.max(0, d / rise)), down = Math.exp(-Math.max(0, d - rise - hold) / fall);
      for (let b = 0; b < 4; b++) raw[i][b] += bands[b] * up * down;
    }
  };
  hits(put, seconds);
  const ear = new Ear(), out = new Uint8Array(n * 4);
  for (let round = 0; round < 2; round++) raw.forEach((r, i) => ear.step(r).forEach((v, b) => { out[i * 4 + b] = Math.round(v * 255); }));
  return out;
}
const some = (n, salt) => { const x = Math.sin(n * 127.1 + salt * 311.7) * 43758.5453; return x - Math.floor(x); };
const kick = (put, t, v = 1) => put(t, [0.06 * v, 0.012 * v, 0.002 * v, 0.0006 * v], 0.11);
const snare = (put, t, v = 1) => put(t, [0.006 * v, 0.022 * v, 0.012 * v, 0.007 * v], 0.08);
const hat = (put, t, v = 1) => put(t, [0, 0.0004 * v, 0.002 * v, 0.006 * v], 0.035);
const pad = (put, t, long, v = 1) => put(t, [0.010 * v, 0.014 * v, 0.004 * v, 0.0008 * v], 0.7, 0.9, long);

const RHYTHMS = [
  { name: 'Calm', about: 'slow chords and a soft drum', beat: 60 / 68, make(put, s) {
    for (let b = 0, t = 0; t < s; b++, t = b * this.beat) {
      if (b % 4 === 0) pad(put, t, 1.6);
      if (b % 4 === 0) kick(put, t, 0.35);
      if (b % 4 === 2) snare(put, t, 0.16);
      if (b % 2) hat(put, t, 0.2);
    } } },
  { name: 'Strong bass', about: 'a drum on every beat', beat: 60 / 124, make(put, s) {
    for (let b = 0, t = 0; t < s; b++, t = b * this.beat) {
      kick(put, t); hat(put, t + this.beat / 2);
      if (b % 2) snare(put, t, 0.5);
      put(t + this.beat / 2, [0.03, 0.006, 0.0006, 0], 0.09);
      if (b % 8 === 7) hat(put, t + this.beat * 0.75, 0.7);
    } } },
  { name: 'Voice', about: 'someone sings over a guitar', beat: 60 / 92, make(put, s) {
    for (let b = 0, t = 0; t < s; b++, t = b * this.beat) {
      put(t, [0.008, 0.012, 0.004, 0.001], 0.3);
      if (b % 16 < 12) for (let k = 0; k < 2; k++) if (some(b * 2 + k, 3) > 0.25)
        put(t + k * this.beat / 2 + 0.03, [0.001, 0.012, 0.03 * (0.5 + some(b * 2 + k, 5)), 0.006], 0.12, 0.05, 0.1 + 0.16 * some(b + k, 7));
      if (b % 4 === 0) kick(put, t, 0.4);
    } } },
  { name: 'Changes a lot', about: 'quiet, then building, then loud', beat: 60 / 140, make(put, s) {
    for (let b = 0, t = 0; t < s; b++, t = b * this.beat) {
      const part = Math.floor(b / 16) % 4;
      if (part === 0) { if (b % 8 === 0) pad(put, t, 2, 0.5); if (b % 4 === 3) hat(put, t, 0.25); }
      if (part === 1) for (let k = 0; k < 1 + Math.floor(b % 16 / 4); k++) snare(put, t + k * this.beat / (1 + Math.floor(b % 16 / 4)), 0.15 + 0.04 * (b % 16));
      if (part >= 2) { kick(put, t); if (b % 2) snare(put, t); hat(put, t + this.beat / 2); hat(put, t + this.beat / 4, 0.6); }
    } } },
];
const TRACKS = RHYTHMS.map(r => {
  const beats = r.name === 'Changes a lot' ? 128 : 64, seconds = Math.round(beats * r.beat * RATE) / RATE;
  return { name: r.name, about: r.about, rate: RATE, seconds, data: madeUp(seconds, r.make.bind(r)) };
});
/** The four numbers at a moment; made-up ones go round. */
function heardAt(track, t) {
  const n = track.data.length / 4;
  let i = Math.floor(t * track.rate);
  if (!track.real) i = ((i % n) + n) % n;
  if (i < 0 || i >= n) return [0, 0, 0, 0];
  return [0, 1, 2, 3].map(b => track.data[i * 4 + b] / 255);
}
