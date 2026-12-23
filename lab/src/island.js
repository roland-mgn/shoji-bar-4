'use strict';
// The island as the bar opens and closes it (liquid.rs): a drop that leaves its pill in the bar,
// with the player inside. Logical pixels, from the upper left corner of the open island.

const HOME = { x: 166, y: -39, w: 60, h: 30 }, ROOM = { left: 32, top: 74, right: 32, bottom: 32 };
const smooth = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };
class Edge {
  constructor(x) { this.x = this.to = x; this.v = 0; this.k = 1; this.c = 2; }
  go(to, [k, ratio]) { this.to = to; this.k = k; this.c = 2 * ratio * Math.sqrt(k); }
  step(dt) {
    for (let n = Math.ceil(dt * 600), h = dt / n, i = 0; i < n; i++) { this.v += (-this.k * (this.x - this.to) - this.c * this.v) * h; this.x += this.v * h; }
    if (Math.abs(this.v) < 0.05 && Math.abs(this.x - this.to) < 0.02) { this.x = this.to; this.v = 0; }
  }
  get still() { return this.x === this.to && !this.v; }
}
const FEEL = { lead: [260, 0.8], trail: [170, 0.92], along: [300, 0.84], home: [620, 1] };

class Island {
  constructor(root) {
    this.root = root; root.classList.add('player', 'island');
    root.innerHTML = `<div class="frost"></div><canvas aria-hidden="true"></canvas>
      <div class="cut"><div class="face"><div class="top"><div class="art"></div><div class="song"></div></div>
      <div class="seek"><time></time><i><u></u></i><time></time></div>
      <div class="buttons">${icon('previous', 24)}<em></em>${icon('next', 24)}</div></div>
      <div class="pill"><div class="mini"></div><s></s><s></s><s></s><s></s></div></div>`;
    const $ = s => root.querySelector(s);
    this.frost = $('.frost'); this.cut = $('.cut'); this.face = $('.face'); this.pill = $('.pill');
    this.art = $('.art'); this.mini = $('.mini'); this.song = $('.song'); this.mid = $('em');
    this.times = root.querySelectorAll('time'); this.bar = $('u');
    this.meter = [...root.querySelectorAll('s')].map(el => ({ el, h: new Edge(2.5) }));
    this.painter = new Painter($('canvas'));
    this.open = true; this.wait = 0; this.fade = new Follow([1], 110); this.shown = {};
    this.edges = { left: new Edge(0), top: new Edge(0), right: new Edge(WIDE), bottom: new Edge(TALL) };
  }
  set(key, value, how) { const old = this.shown[key]; if (old !== value) { this.shown[key] = value; how(value, old); } }
  /** The old one goes as the new one comes, as `for_each` in the bar has it. */
  swap(box, make, first, from) {
    const next = make(), how = { duration: 420, easing: 'cubic-bezier(.32,.72,0,1)', fill: 'both' }, off = x => ({ opacity: 0, transform: `translateX(${x}px)` }), on = { opacity: 1, transform: 'none' };
    for (const old of box.children) old.animate([on, off(-from)], how).onfinish = () => old.remove();
    box.append(next); if (!first) next.animate([off(from), on], how);
  }
  content(cover, playing, at, long, heard) {
    this.set('cover', cover, (c, old) => {
      const el = (name, html = '') => { const d = document.createElement('div'); d.className = name; d.innerHTML = html; return d; };
      for (const box of [this.art, this.mini]) this.swap(box, () => { const d = el('pic'); d.style.backgroundImage = `url(${c.url})`; return d; }, !old, 0);
      this.swap(this.song, () => { const d = el('words', '<b></b><span></span>'); d.children[0].textContent = c.title; d.children[1].textContent = c.by; return d; }, !old, 28);
      this.pill.style.setProperty('--accent', c.accent);
    });
    this.set('playing', playing, p => { this.mid.innerHTML = icon(p ? 'pause' : 'play', 30); });
    this.set('at', clock(at), v => { this.times[0].textContent = v; });
    this.set('long', clock(long), v => { this.times[1].textContent = v; });
    this.set('part', (Math.min(1, at / long) * 100).toFixed(1), v => { this.bar.style.width = v + '%'; });
    this.meter.forEach((m, i) => m.h.go(2.5 + 10.5 * (playing ? heard[i] : 0), [380, 0.78]));
  }
  go(open) {
    if (open === this.open) return;
    this.open = open; this.fade.to([open ? 1 : 0]); const e = this.edges;
    if (open) { this.wait = 0; e.left.go(0, FEEL.along); e.right.go(WIDE, FEEL.along); e.top.go(0, FEEL.trail); e.bottom.go(TALL, FEEL.lead); }
    // The bar needs two frames to make the pill's place again.
    else this.wait = 2 / 60;
  }
  /** True while it moves. */
  step(dt) {
    const e = this.edges, all = Object.values(e);
    if (this.wait > 0 && (this.wait -= dt) <= 0) { e.left.go(HOME.x, FEEL.home); e.right.go(HOME.x + HOME.w, FEEL.home); e.top.go(HOME.y, FEEL.home); e.bottom.go(HOME.y + HOME.h, FEEL.home); }
    const still = all.every(x => x.still) && this.wait <= 0 && this.fade.t >= this.fade.ms;
    all.forEach(x => x.step(dt)); this.fade.step(dt);
    if (!this.open) this.meter.forEach(m => { m.h.step(dt); m.el.style.height = Math.min(13, Math.max(2.5, m.h.x)).toFixed(1) + 'px'; });
    return !still;
  }
  paint(kind, params) {
    const e = this.edges, x = e.left.x, y = e.top.x, w = Math.max(1, e.right.x - x), h = Math.max(1, e.bottom.x - y);
    const way = Math.min(1, Math.max(0, (w - HOME.w) / (WIDE - HOME.w))), radius = HOME.h / 2 + (CORNER - HOME.h / 2) * way, fade = this.fade.v[0];
    const light = Math.min(smooth(0.25, 0.9, way), fade), clear = Math.min(smooth(0.45, 0.95, way), fade), black = 1 - smooth(0.05, 0.6, way);
    const put = `left:${x}px;top:${y}px;width:${w}px;height:${h}px;border-radius:${Math.min(radius, h / 2)}px`;
    this.set('place', put, v => { this.frost.style.cssText = v; this.cut.style.cssText = v; });
    this.set('face', `left:${((w - WIDE) / 2).toFixed(2)}px;opacity:${clear.toFixed(3)};filter:${clear > 0.98 ? 'none' : `blur(${((1 - clear) * 7).toFixed(2)}px)`}`, v => { this.face.style.cssText = v; });
    this.set('pill', (1 - smooth(0, 0.28, way)).toFixed(3), v => { this.pill.style.opacity = v; });

    const dpr = window.devicePixelRatio || 1, p = this.painter, px = v => Math.round(v * dpr);
    const W = px(WIDE + ROOM.left + ROOM.right), H = px(TALL + ROOM.top + ROOM.bottom);
    // As many dots as the screen has there, or everything would be drawn again a little blurred.
    this.set('size', W + ' ' + H + ' ' + dpr, () => { p.canvas.style.width = W / dpr + 'px'; p.canvas.style.height = H / dpr + 'px'; });
    p.begin(W, H);
    const left = Math.floor(x - 32), top = Math.floor(y - 32), box = { x: px(ROOM.left + left), y: px(ROOM.top + top), w: px(Math.ceil(x + w + 32) - left), h: px(Math.ceil(y + h + 32) - top) };
    p.glass([x - left, y - top, w, h], box, dpr, radius, black, 1);
    if (light > 0.003) p.timed(() => p.draw(kind, pack(params, p.p), { x: px(ROOM.left + x), y: px(ROOM.top + y), w: px(w), h: px(h) }, dpr, radius * dpr, light));
  }
}
