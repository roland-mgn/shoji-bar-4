'use strict';
// Three ways from the sound to the pulse. All take the bar's raw band strengths, 60 times a second,
// and give what the shader gets: four numbers from 0 to 1, about 0.3 at rest.
//
//   level   as the bar does today: how loud each part is against how loud it usually is
//   hits    a pulse starts when something begins, a drum or a new note, and dies away by itself
//   tempo   as `hits`, and once the beat is regular the next one is known before it comes
//
// `s.wait` holds the light back by so many ms, for headphones that play later than the bar hears.
// `s.ahead` has it brightest so many ms sooner, which only a known beat can do.

const HZ = 60, KEEP = 480;
class Pulse {
  constructor() {
    this.ear = new Ear(); this.beats = [0, 1, 2, 3].map(() => new Beat());
    this.top = [1e-3, 1e-3, 1e-3, 1e-3]; this.old = [];
    this.mean = [0, 0, 0, 0, 0]; this.dev = [0.05, 0.05, 0.05, 0.05, 0.05];
    this.env = [0, 0, 0, 0, 0]; this.aim = [0, 0, 0, 0, 0]; this.last = [-9, -9, -9, -9, -9]; this.prev = [0, 0, 0, 0, 0];
    this.flux = new Float32Array(KEEP); this.n = 0; this.t = 0;
    this.period = 0; this.next = 0; this.sure = 0; this.power = 0.5; this.shape = 0; this.k = 0; this.shown = []; this.level = [REST, REST, REST, REST];
  }
  /** The music is paused: the bar stops listening, and starts afresh when it goes on. */
  quiet() {
    this.ear = new Ear(); this.heard = [0, 0, 0, 0]; this.old = []; this.n = 0; this.sure = 0; this.aim.fill(0); this.prev.fill(0);
  }
  /** One step of 1/60 s. */
  hear(raw, s) {
    const heard = this.ear.step(raw).slice();
    this.t += 1 / HZ;
    // How much louder each part got, against its loudest lately. Nearly the plain strength: on the
    // ear's own scale a soft bass note between the drums counts as much as the drum.
    const l = raw.map((r, i) => {
      this.top[i] = Math.max(this.top[i] * 0.9985, r, 0.0012, Math.max(...raw) * 0.02);
      return (r / this.top[i]) ** 0.9;
    });
    this.old.unshift(l); if (this.old.length > 5) this.old.length = 5;
    const was = i => Math.max(...this.old.slice(2).map(o => o[i]), 0);
    const up = this.old.length < 4 ? [0, 0, 0, 0] : l.map((v, i) => Math.max(0, v - was(i)));
    const w = s.share, all = (up[0] * w[0] + up[1] * w[1] + up[2] * w[2] + up[3] * w[3]) / Math.max(0.01, w[0] + w[1] + w[2] + w[3]);
    [...up, all].forEach((v, i) => {
      const line = this.mean[i] + 1.3 * this.dev[i] + 0.05;
      if (v > line && v >= this.prev[i] && this.t - this.last[i] > 0.17) { this.aim[i] = Math.min(1, 0.35 + (v - line) * 1.4); this.last[i] = this.t; }
      else if (v > line && this.t - this.last[i] < 0.06) this.aim[i] = Math.max(this.aim[i], Math.min(1, 0.35 + (v - line) * 1.4));
      this.mean[i] += (v - this.mean[i]) * 0.012; this.dev[i] += (Math.abs(v - this.mean[i]) - this.dev[i]) * 0.012;
      this.prev[i] = v;
    });
    this.flux[this.n++ % KEEP] = all;
    if (s.follow === 'tempo' && this.n % 15 === 0 && this.n > 180) this.find();
    return this.heard = heard;
  }
  /** The tempo, and when the next beat is, from the last 8 seconds of beginnings. */
  find() {
    const len = Math.min(this.n, KEEP), f = new Float32Array(len); let m = 0;
    for (let i = 0; i < len; i++) m += f[i] = this.flux[(this.n - len + i) % KEEP];
    m /= len; for (let i = 0; i < len; i++) f[i] = Math.max(0, f[i] - m);
    const ac = new Float32Array(260); let zero = 1e-6;
    for (let i = 0; i < len; i++) zero += f[i] * f[i];
    for (let lag = 15; lag < 260 && lag < len; lag++) { let a = 0; for (let i = lag; i < len; i++) a += f[i] * f[i - lag]; ac[lag] = a / zero * len / (len - lag); }
    const at = x => { const i = Math.floor(x); return i + 1 < 260 ? ac[i] + (ac[i + 1] - ac[i]) * (x - i) : 0; };
    let best = 0, lag = 0;
    for (let p = 20; p <= 60; p += 0.1) {
      const near = Math.max(at(p), at(p - 0.6), at(p + 0.6)), v = (near + at(2 * p) + at(3 * p) + at(4 * p)) / 4 * Math.exp(-0.5 * (Math.log2(p / 30) / 0.9) ** 2);
      const hold = this.period && Math.abs(p / HZ / this.period - 1) < 0.04 ? 1.15 : 1;
      if (v * hold > best) { best = v * hold; lag = p; }
    }
    if (!lag) return;
    // Where in the beat the beginnings are, the later ones counting more.
    let top = 0, phase = 0, sum = 1e-6;
    for (let q = 0; q < lag; q += 0.5) {
      let v = 0; for (let k = 0; q + k * lag < len - 1; k++) { const x = len - 1 - q - k * lag, i = Math.floor(x); v += (f[i] + (f[Math.min(len - 1, i + 1)] - f[i]) * (x - i)) * 0.9 ** k; }
      sum += v; if (v > top) { top = v; phase = q; }
    }
    const clear = Math.min(1, Math.max(0, (best - 0.16) / 0.3)) * Math.min(1, Math.max(0, (top / (sum / (lag * 2)) - 2.5) / 4));
    this.sure += (clear - this.sure) * 0.3;
    const period = lag / HZ, next = this.t - phase / HZ + period, same = this.period && Math.abs(period / this.period - 1) < 0.04;
    if (same) {
      this.period += (period - this.period) * 0.25;
      let off = next - this.next; off -= Math.round(off / this.period) * this.period;
      this.next += off * (Math.abs(off) > 0.12 ? 1 : 0.3);
    } else { this.period = period; this.next = next; this.sure *= 0.5; }
  }
  /** The numbers for a picture, `dt` after the last. */
  show(dt, s) {
    const now = this.now(dt, s);
    if (!s.wait) { this.shown.length = 0; return now; }
    this.shown.unshift([dt, now]); if (this.shown.length > 90) this.shown.length = 90;
    let i = 0, left = s.wait / 1000;
    while (i < this.shown.length - 1 && left > this.shown[i][0]) left -= this.shown[i++][0];
    const a = this.shown[i][1], b = this.shown[Math.min(i + 1, this.shown.length - 1)][1], k = Math.min(1, left / this.shown[i][0]);
    return a.map((v, j) => v + (b[j] - v) * k);
  }
  now(dt, s) {
    this.beats.forEach((b, i) => b.step(this.heard ? this.heard[i] : 0, dt, s));
    if (s.follow === 'level') return this.beats.map(b => b.now);
    const up = 1 - Math.exp(-s.attack * 2.2 * dt), down = Math.exp(-s.release * dt);
    for (let i = 0; i < 5; i++) {
      if (this.aim[i] > this.env[i]) { this.env[i] += (this.aim[i] - this.env[i]) * up; if (this.aim[i] - this.env[i] < 0.12) this.aim[i] = 0; }
      else { this.aim[i] = 0; this.env[i] *= down; }
    }
    let out = this.env;
    if (s.follow === 'tempo' && this.period) {
      while (this.next < this.t - this.period / 2) this.next += this.period;
      // The light is brightest `ahead` before the beat is heard here, to be seen just with it.
      let to = this.t + (s.ahead || 0) / 1000 - this.next; to -= Math.round(to / this.period) * this.period;
      // It dies away until `rise` before the next one, and climbs from where it is then.
      const rise = Math.min(0.2, Math.max(0.04, 1.44 / s.attack)), rest = Math.exp(-(this.period - rise) * s.release);
      const want = to >= 0 ? Math.exp(-to * s.release) : to < -rise ? Math.exp(-(to + this.period) * s.release)
        : rest + (1 - rest) * (0.5 + 0.5 * Math.cos(Math.PI * to / rise));
      // Finding the beat anew must not show as a jump: never faster than a normal rise.
      this.shape += Math.max(-1.62 / rise * dt, Math.min(1.62 / rise * dt, want - this.shape)); const shape = this.shape;
      const lately = this.t - this.last[4];
      if (lately < 0.05) this.power += (Math.max(this.aim[4], this.env[4]) - this.power) * 0.2;
      const alive = Math.max(0, Math.min(1, 1.6 - lately / (this.period * 2)));
      const k = this.k += (this.sure * alive - this.k) * (1 - Math.exp(-4 * dt));
      out = this.env.map((e, i) => e * (1 - k * (i === 4 || i === 0 ? 1 : 0.6)) + shape * Math.min(1, this.power * 1.1) * k * (i === 4 || i === 0 ? 1 : 0.6));
    }
    // The shader's bass carries what all share.
    return [Math.max(out[4], out[0] * 0.6), out[1], out[2], out[3]].map(v => 0.2 + 0.8 * Math.min(1, v));
  }
}
if (typeof module !== 'undefined') module.exports = { Pulse };
