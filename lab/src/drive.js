'use strict';
// What `clouds` in aura.rs does between the sound and the shader.

function bezier(x1, y1, x2, y2) {
  const at = (a, b, t) => 3 * a * t * (1 - t) ** 2 + 3 * b * t * t * (1 - t) + t ** 3;
  return x => {
    if (x <= 0) return 0; if (x >= 1) return 1;
    let lo = 0, hi = 1;
    for (let i = 0; i < 24; i++) { const m = (lo + hi) / 2; if (at(x1, x2, m) < x) lo = m; else hi = m; }
    return at(y1, y2, (lo + hi) / 2);
  };
}
const easeOut = bezier(0, 0, 0.58, 1), appleFluid = bezier(0.32, 0.72, 0, 1);

/** A list of numbers that goes to a new value in `ms`, from wherever it is. */
class Follow {
  constructor(v, ms, ease = easeOut) { this.a = this.b = this.v = v; this.ms = ms; this.ease = ease; this.t = ms; }
  to(v) { if (v.length !== this.b.length || v.some((x, i) => x !== this.b[i])) { this.a = this.v; this.b = v; this.t = 0; } }
  step(dt) {
    this.t = Math.min(this.ms, this.t + dt * 1000);
    const k = this.ease(this.t / this.ms);
    return this.v = k >= 1 ? this.b : this.b.map((x, i) => this.a[i] + (x - this.a[i]) * k);
  }
}

const SETTLE = 2.3;
class Drive {
  constructor(time, cover) {
    this.time = time; this.pace = 0; this.rested = SETTLE; this.due = 0;
    this.beats = [new Beat(), new Beat(), new Beat(), new Beat()];
    this.log = [];
    this.colors = new Follow(cover.colors.flat(), 900);
    this.grid = new Follow(cover.grid.flat(), 900);
    this.level = new Follow([0.72], 2000);
    this.now = [REST, REST, REST, REST];
  }
  /** True when a new picture is due. `heard` is the bar's four numbers; `show` makes the pulse of
   *  them for a picture some seconds after the last, and without it it is the bar's own. */
  step(dt, heard, playing, cover, s, show) {
    this.colors.to(cover.colors.flat()); this.grid.to(cover.grid.flat()); this.level.to([playing ? 1 : 0.72]);
    const moving = this.colors.t < this.colors.ms || this.level.t < this.level.ms;
    this.colors.step(dt); this.grid.step(dt); this.level.step(dt);
    this.rested = playing ? 0 : this.rested + dt;
    if (this.rested >= SETTLE) { this.due = 0; return moving; }
    this.due += dt;
    const every = 1 / s.fps;
    if (this.due < every - 0.002) return false;
    const d = Math.min(0.5, this.due);
    this.due = Math.max(0, Math.min(every, this.due - every));
    this.pace += ((playing ? 1 : 0) - this.pace) * (1 - Math.exp(-1.9 * d));
    this.time += d * this.pace * s.speed;
    if (show) this.now = show(d);
    else { this.beats.forEach((b, i) => b.step(heard[i], d, s)); this.now = this.beats.map(b => b.now); }
    this.log.unshift([d, this.now]);
    if (this.log.length > 80) this.log.length = 80;
    return true;
  }
  /** The beat now and at every 1/30 s before. */
  past() {
    const out = []; let i = 0, t = 0;
    for (let k = 0; k < 16; k++) {
      while (i < this.log.length - 1 && t + this.log[i][0] < k / 30 - 1e-6) t += this.log[i++][0];
      out.push(this.log[i] ? this.log[i][1] : this.now);
    }
    return out;
  }
  params(s) {
    const cut = (v, n) => Array.from({ length: n }, (_, i) => [v[i * 3], v[i * 3 + 1], v[i * 3 + 2]]);
    return { ...s, colors: cut(this.colors.v, 4), cover: cut(this.grid.v, 25), past: this.past(), time: this.time, level: this.level.v[0], fade: 0 };
  }
}
