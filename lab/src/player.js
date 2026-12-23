'use strict';
// The player as the bar lays it out, in logical pixels, on its own piece of wallpaper.

const WIDE = 392, TALL = 170, REACH = 32, CORNER = 24, PILL = { w: 46, h: 26 };
const ICONS = {
  play: 'M7 5.2C7 3.6 8.7 2.7 10 3.5L20.4 10.3C21.6 11.1 21.6 12.9 20.4 13.7L10 20.5C8.7 21.3 7 20.4 7 18.8Z',
  pause: 'M7.5 3.5H8.5A2 2 0 0 1 10.5 5.5V18.5A2 2 0 0 1 8.5 20.5H7.5A2 2 0 0 1 5.5 18.5V5.5A2 2 0 0 1 7.5 3.5ZM15.5 3.5H16.5A2 2 0 0 1 18.5 5.5V18.5A2 2 0 0 1 16.5 20.5H15.5A2 2 0 0 1 13.5 18.5V5.5A2 2 0 0 1 15.5 3.5Z',
  next: 'M1.5 7.2C1.5 5.8 3 5 4.2 5.8L11.2 10.3V7.2C11.2 5.8 12.7 5 13.9 5.8L21.4 10.6C22.4 11.3 22.4 12.7 21.4 13.4L13.9 18.2C12.7 19 11.2 18.2 11.2 16.8V13.7L4.2 18.2C3 19 1.5 18.2 1.5 16.8Z',
  previous: 'M22.5 7.2C22.5 5.8 21 5 19.8 5.8L12.8 10.3V7.2C12.8 5.8 11.3 5 10.1 5.8L2.6 10.6C1.6 11.3 1.6 12.7 2.6 13.4L10.1 18.2C11.3 19 12.8 18.2 12.8 16.8V13.7L19.8 18.2C21 19 22.5 18.2 22.5 16.8Z',
};
const icon = (name, size) => `<svg viewBox="0 0 24 24" width="${size}" height="${size}" aria-hidden="true"><path fill="currentColor" d="${ICONS[name]}"/></svg>`;
const clock = s => Math.floor(s / 60) + ':' + String(Math.floor(s % 60)).padStart(2, '0');

class Player {
  constructor(root) {
    this.root = root;
    root.classList.add('player');
    root.innerHTML = `<div class="frost"></div><canvas aria-hidden="true"></canvas>
      <div class="face"><div class="top"><div class="art"></div><div class="song"><b></b><span></span></div></div>
      <div class="seek"><time></time><i><u></u></i><time></time></div>
      <div class="buttons">${icon('previous', 24)}<em></em>${icon('next', 24)}</div></div>`;
    const $ = s => root.querySelector(s);
    this.frost = $('.frost'); this.canvas = $('canvas'); this.face = $('.face');
    this.art = $('.art'); this.title = $('b'); this.by = $('.song span');
    this.times = root.querySelectorAll('time'); this.bar = $('u'); this.mid = $('em');
    this.painter = new Painter(this.canvas);
    this.shown = {};
  }
  set(key, value, how) { if (this.shown[key] !== value) { this.shown[key] = value; how(value); } }
  content(cover, playing, at, long) {
    this.set('cover', cover, c => { this.art.style.backgroundImage = `url(${c.url})`; this.title.textContent = c.title; this.by.textContent = c.by; });
    this.set('playing', playing, p => { this.mid.innerHTML = icon(p ? 'pause' : 'play', 30); });
    this.set('at', clock(at), v => { this.times[0].textContent = v; });
    this.set('long', clock(long), v => { this.times[1].textContent = v; });
    this.set('part', (at / long * 100).toFixed(1), v => { this.bar.style.width = v + '%'; });
  }
  /** Draws the glass and the light over it. `shape` is where the drop is, all of it by default. */
  paint(settings, params, shape = { x: 0, y: 0, w: WIDE, h: TALL, radius: CORNER, light: 1, black: 0 }) {
    const dpr = window.devicePixelRatio || 1, p = this.painter, px = v => Math.round(v * dpr);
    p.begin(px(WIDE + 2 * REACH), px(TALL + 2 * REACH));
    const all = { x: 0, y: 0, w: p.canvas.width, h: p.canvas.height };
    p.glass([REACH + shape.x, REACH + shape.y, shape.w, shape.h], all, dpr, shape.radius, shape.black, 1);
    if (shape.light > 0.003) p.draw(settings.kind, pack(params, p.p), { x: px(REACH + shape.x), y: px(REACH + shape.y), w: px(shape.w), h: px(shape.h) }, dpr, shape.radius * dpr, shape.light);
  }
}
