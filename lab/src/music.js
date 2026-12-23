'use strict';
// Made-up rhythms one can hear, and the bar's own analysis of them (spectrum.rs, line by line).

const SOUND = 24000, HEAR = 60, SPAN = 512, HOP = SOUND / HEAR;
const RANGES = [[45, 180], [180, 650], [650, 2600], [2600, 9000]];

/** Things to play, added into a loop: what goes past its end comes in at its start. */
function band(x) {
  let seed = 7;
  const n = x.length, noise = () => (seed = seed * 16807 % 2147483647) / 1073741823.5 - 1;
  const add = (t, long, f) => { const a = Math.round(t * SOUND), m = Math.floor(long * SOUND); for (let i = 0; i < m; i++) x[(a + i) % n] += f(i / SOUND); };
  const W = 2 * Math.PI;
  return {
    kick: (t, v = 1) => add(t, 0.5, d => 0.55 * v * Math.sin(W * (48 * d + 2.8 * (1 - Math.exp(-d / 0.03)))) * Math.exp(-d / 0.13)),
    snare: (t, v = 1) => add(t, 0.35, d => 0.26 * v * (noise() * Math.exp(-d / 0.06) + 0.7 * Math.sin(W * 190 * d) * Math.exp(-d / 0.05))),
    hat: (t, v = 1) => { let last = 0; add(t, 0.12, d => { const w = noise(), h = w - last; last = w; return 0.07 * v * h * Math.exp(-d / 0.022); }); },
    note: (t, hz, long, v = 1, rise = 0.008) => add(t, long + 0.15, d => 0.14 * v * Math.min(1, d / rise) * Math.min(1, (long + 0.15 - d) / 0.15) * Math.exp(-d * 0.9) * (Math.sin(W * hz * d) + 0.4 * Math.sin(2 * W * hz * d) + 0.15 * Math.sin(3 * W * hz * d))),
    pluck: (t, hz, v = 1) => add(t, 1.4, d => 0.11 * v * Math.min(1, d / 0.004) * [1, 2, 3, 4, 5].reduce((s, h) => s + Math.sin(W * hz * h * d) / h * Math.exp(-d * (2.2 + 1.6 * h)), 0)),
    voice: (t, hz, long, v = 1) => add(t, long, d => 0.1 * v * Math.min(1, d / 0.05) * Math.min(1, (long - d) / 0.09) * [1, 2, 3, 4, 5, 6, 8].reduce((s, h) => s + Math.sin(W * hz * h * d + h * 0.09 * Math.sin(33 * d) * Math.min(1, d / 0.3)) * [0, 0.5, 0.8, 0.9, 0.4, 0.3, 0.25, 0, 0.2][h], 0)),
  };
}
const some = (n, salt) => { const v = Math.sin(n * 127.1 + salt * 311.7) * 43758.5453; return v - Math.floor(v); };
const A = 110, key = n => A * 2 ** (n / 12);
const RHYTHMS = [
  { name: 'Calm', about: 'slow chords and a soft drum', bpm: 70, beats: 32, play(b, i, t, p) {
    const c = [[3, 7, 10], [-2, 2, 5], [0, 3, 7], [-4, 0, 3]][Math.floor(i / 4) % 4];
    if (i % 4 === 0) { c.forEach(n => b.note(t, key(n + 12), p * 3.7, 0.5, 0.35)); b.note(t, key(c[0]), p * 3.4, 0.9, 0.05); b.kick(t, 0.3); }
    b.pluck(t, key(c[[0, 1, 2, 1][i % 4]] + 24), 0.8); if (i % 2) b.pluck(t + p / 2, key(c[2] + 24), 0.45);
    if (i % 4 === 2) b.hat(t, 0.6);
  } },
  { name: 'Strong bass', about: 'a drum on every beat', bpm: 124, beats: 64, play(b, i, t, p) {
    const root = [-12, -12, -9, -14][Math.floor(i / 8) % 4];
    b.kick(t); b.hat(t + p / 2, 1.2); if (i % 2) b.snare(t, 0.7); if (i % 8 === 7) b.hat(t + p * 0.75);
    b.note(t + p / 2, key(root), p * 0.42, 2.2); if (i % 4 === 3) b.note(t + p * 0.75, key(root + 12), p * 0.2, 1.2);
    if (i % 4 === 0 || i % 8 === 3) [12, 15, 19].forEach(n => b.pluck(t + (i % 8 === 3 ? p / 2 : 0), key(root + 12 + n), 0.8));
  } },
  { name: 'Voice', about: 'someone sings over a guitar', bpm: 92, beats: 48, play(b, i, t, p) {
    const c = [[3, 10, 15, 19], [-2, 5, 10, 14], [0, 7, 12, 15], [-4, 3, 8, 12]][Math.floor(i / 4) % 4];
    b.pluck(t, key(c[i % 4]), 1.4); b.pluck(t + p / 2, key(c[(i + 2) % 4] + 12), 0.9);
    if (i % 4 === 0) { b.kick(t, 0.45); b.note(t, key(c[0]), p * 1.8, 0.9); } if (i % 4 === 2) b.snare(t, 0.35);
    const tune = [[15, 1], [17, 0.5], [19, 1.4], [15, 0.9], [14, 1], [12, 1.5], [10, 0.5], [12, 1.8]];
    if (i % 16 < 13 && i % 2 === 0) { const [n, long] = tune[Math.floor(i / 2) % 8]; b.voice(t + p * 0.04, key(n), p * long, 1.7); if (long < 1) b.voice(t + p * 0.55, key(n + 2), p * 0.8, 1.5); }
  } },
  { name: 'Changes a lot', about: 'quiet, then building, then loud', bpm: 140, beats: 128, play(b, i, t, p) {
    const part = Math.floor(i / 16) % 4, k = i % 16, root = [-12, -9, -14, -7][Math.floor(i / 8) % 4];
    if (part === 0 && k % 8 === 0) [12, 15, 19].forEach(n => b.note(t, key(root + 12 + n), p * 7, 0.45, 0.6));
    if (part === 0 && k % 4 === 3) b.hat(t, 0.5);
    if (part === 1) { const m = 1 + Math.floor(k / 4); for (let j = 0; j < m; j++) b.snare(t + j * p / m, 0.12 + 0.045 * k); b.note(t, key(root + 12), p * 0.8, 0.4 + 0.05 * k); }
    if (part >= 2) { b.kick(t); if (k % 2) b.snare(t); b.hat(t + p / 2, 1.2); b.hat(t + p / 4, 0.6); b.note(t + p / 2, key(root), p * 0.4, 2); if (k % 4 === 0) [12, 19, 24].forEach(n => b.pluck(t, key(root + 12 + n))); }
  } },
  { name: 'Timing test', about: 'one clear drum, again and again', bpm: 90, beats: 12, hidden: true, play(b, i, t) { b.kick(t, 1.3); b.snare(t, 0.9); b.hat(t, 2); } },
];

function synth(r) {
  const p = 60 / r.bpm, x = new Float32Array(Math.round(r.beats * p * HEAR) * HOP), b = band(x), each = x.length / SOUND / r.beats;
  for (let i = 0; i < r.beats; i++) r.play(b, i, i * each, each);
  let most = 0; for (const v of x) most = Math.max(most, Math.abs(v));
  for (let i = 0; i < x.length; i++) x[i] *= 0.7 / most;
  return x;
}

const HANN = Float64Array.from({ length: SPAN }, (_, i) => 0.5 * (1 - Math.cos(2 * Math.PI * i / (SPAN - 1))));
const TURN = Array.from({ length: 10 }, (_, k) => { const len = 2 << k; return Float64Array.from({ length: len }, (_, i) => i % 2 ? Math.sin(-2 * Math.PI * (i >> 1) / len) : Math.cos(2 * Math.PI * (i >> 1) / len)); });
function fft(re, im) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) { let bit = n >> 1; for (; j & bit; bit >>= 1) j ^= bit; j ^= bit; if (i < j) { let t = re[i]; re[i] = re[j]; re[j] = t; t = im[i]; im[i] = im[j]; im[j] = t; } }
  for (let len = 2, w = 0; len <= n; len <<= 1, w++) for (let s = 0; s < n; s += len) for (let k = 0; k < len / 2; k++) {
    const e = s + k, o = e + len / 2, c = TURN[w][2 * k], d = TURN[w][2 * k + 1], tr = c * re[o] - d * im[o], ti = c * im[o] + d * re[o];
    re[o] = re[e] - tr; im[o] = im[e] - ti; re[e] += tr; im[e] += ti;
  }
}
/** The four strengths 60 times a second. Entry `i` is known once (i + 1) / 60 s have been played. */
function analyse(x, loop = true) {
  const n = Math.floor(x.length / HOP), out = new Float32Array(n * 4), re = new Float64Array(SPAN), im = new Float64Array(SPAN), hz = SOUND / SPAN;
  const bins = RANGES.map(([lo, hi]) => [Math.max(1, Math.floor(lo / hz)), Math.min(Math.ceil(hi / hz), SPAN / 2 - 1)]);
  for (let i = 0; i < n; i++) {
    const at = (i + 1) * HOP - SPAN;
    for (let k = 0; k < SPAN; k++) { const j = at + k; re[k] = (j >= 0 ? x[j] : loop ? x[j + x.length] : 0) * HANN[k]; im[k] = 0; }
    fft(re, im);
    bins.forEach(([a, b], m) => { let e = 0; for (let k = a; k <= b; k++) e += (re[k] * re[k] + im[k] * im[k]) / (SPAN / 2) ** 2; out[i * 4 + m] = Math.sqrt(e / (b - a + 1)); });
  }
  return out;
}

class Track {
  constructor(r) { Object.assign(this, { name: r.name, about: r.about, hidden: r.hidden, r, loop: true }); }
  ready() { if (!this.raw) { this.sound = synth(this.r); this.raw = analyse(this.sound); this.seconds = this.sound.length / SOUND; } return this; }
  at(i) { const n = this.raw.length / 4; if (this.loop) i = ((i % n) + n) % n; return i < 0 || i >= n ? [0, 0, 0, 0] : [this.raw[i * 4], this.raw[i * 4 + 1], this.raw[i * 4 + 2], this.raw[i * 4 + 3]]; }
}
/** A song the recorder listened to: its four strengths, each as 16 bits on a scale of loudness. */
class Song extends Track {
  constructor(o) { super({ name: o.name, about: o.about || 'your song' }); this.loop = false; this.real = true;
    const b = atob(o.raw), v = new DataView(Uint8Array.from(b, c => c.charCodeAt(0)).buffer);
    this.raw = Float32Array.from({ length: b.length / 2 }, (_, i) => { const u = v.getUint16(i * 2, true); return u ? 2 ** (u / 65535 * 20 - 20) : 0; });
    this.seconds = this.raw.length / 4 / HEAR; }
  ready() { return this; }
}
if (typeof module !== 'undefined') module.exports = { SOUND, HEAR, HOP, RHYTHMS, Track, Song, synth, analyse };
