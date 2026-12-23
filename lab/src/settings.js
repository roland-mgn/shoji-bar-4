'use strict';
// Every setting: its name, its range, how it is written, and the presets. No page in here.

const pct = v => Math.round(v * 100) + '%', times = v => v.toFixed(2).replace(/0$/, '') + '×';
const secs = v => v.toFixed(v < 10 ? 1 : 0) + ' s', ms = v => Math.round(1000 / v) + ' ms', plain = v => String(+v.toFixed(2));
// key, name, least, most, step, how it is written, what it does
const MAIN = [
  ['amount', 'Pulse', 0, 2, 0.01, pct, 'How much the light answers the music. 0% stays even.'],
  ['soft', 'Blur', 0, 1, 0.01, pct, 'How far each light spreads before it fades.'],
  ['size', 'Size', 0.3, 1.2, 0.01, pct, 'How large the lights are. 100% is as tall as the player.'],
  ['speed', 'Speed', 0, 3, 0.01, times, 'How quickly they drift, go out and come back.'],
  ['strength', 'Color strength', 0, 1.5, 0.01, pct, '100% is the color of the cover, 0% is grey.'],
  ['lights', 'Number of lights', 1, 10, 1, plain, 'More lights fill the glass, fewer leave dark places.'],
];
const ADVANCED = [
  ['Pulse', [
    ['pulse', 'Brighter with the beat', 0, 1, 0.01, pct, 'Extra light on a beat.'],
    ['glow', 'Glow on the beat', 0, 1, 0.01, pct, 'Adds light, so that the beat is also seen over a bright wallpaper. “Now” has none.'],
    ['grow', 'Wider with the beat', 0, 0.5, 0.01, pct, 'Extra size on a beat.'],
    ['attack', 'How fast it rises', 5, 40, 0.1, ms, 'Further right is quicker.'],
    ['release', 'How fast it fades', 1, 12, 0.1, ms, 'Further right is quicker.'],
    ['own', 'Lights with their own sound', 0, 1, 0.01, pct, '0%: all pulse together. 100%: each follows one part of the music.'],
    ['travel', 'Spreads from the cover', 0, 0.5, 0.01, secs, 'How long a pulse takes to cross the player.'],
    ['quiet', 'Calm in quiet songs', 0.02, 0.5, 0.01, pct, 'Only for the pulse “As now”. More keeps small sounds from showing.'],
  ]],
  ['What it listens to', [
    ['share0', 'Bass', 0, 1, 0.01, pct, 'Bass drum and bass guitar.'],
    ['share1', 'Low middle', 0, 1, 0.01, pct, 'Snare drum, guitar, deep voices.'],
    ['share2', 'High middle', 0, 1, 0.01, pct, 'Voices and melody.'],
    ['share3', 'Treble', 0, 1, 0.01, pct, 'Cymbals and hiss.'],
  ]],
  ['Movement', [
    ['life', 'Life of a light', 4, 30, 0.1, secs, 'How long one takes to come, drift and go.'],
    ['drift', 'Drift', 0, 2, 0.01, pct, 'How far it moves in that time.'],
  ]],
  ['Shape', [
    ['vary', 'Different sizes', 0, 0.6, 0.01, pct, 'Only for lamps.'],
    ['stretch', 'Long rather than round', 0, 2, 0.01, pct, ''],
    ['uneven', 'Uneven glass', 0, 0.3, 0.005, pct, 'Bends the lights a little, so that none looks round.'],
  ]],
  ['Light and color', [
    ['bright', 'Brightness', 0.05, 1, 0.01, pct, 'Light between the beats.'],
    ['density', 'How much it covers', 0.4, 4, 0.01, times, 'More hides the wallpaper behind the lights.'],
    ['text', 'Dimming behind the text', 0, 0.5, 0.01, pct, ''],
    ['blend', 'Clean color mixing', 0, 1, 0.01, pct, '0% mixes as the bar does now, 100% avoids grey where colors meet.'],
    ['grain', 'Grain', 0, 6, 0.1, plain, 'Fine noise against color steps.'],
  ]],
];
const FOLLOWS = [['level', 'As now', 'Follows how loud each part is.'], ['hits', 'Every hit', 'A pulse for each drum or new note.'], ['tempo', 'On the beat', 'Learns the rhythm and is ready for the next beat.']];
const KIND_NAMES = { lamps: 'Lamps', cover: 'Cover light', veil: 'Veils', field: 'Color field', water: 'Water light' };
const FIELDS = [...MAIN, ...ADVANCED.flatMap(g => g[1])];
const TIMING = [-60, 400];

const made = (name, about, s) => ({ name, about, s: { ...NOW, amount: 1, follow: 'tempo', fps: 60, attack: 16, glow: 0.7, share: [1, 0.5, 0.3, 0], ...s } });
const PRESETS = [
  { name: 'Now', about: 'What the bar draws today', s: { ...NOW, amount: 1, follow: 'level' } },
  made('Softer lamps', 'Longer lamps through uneven glass', { lights: 6, size: 0.5, vary: 0.3, grow: 0.12, bright: 0.5, pulse: 0.5, own: 0.35, drift: 1, soft: 0.6, uneven: 0.11, stretch: 0.8, blend: 1, text: 0.2 }),
  made('Cover light', 'The cover itself, very soft', { ...KINDS.cover, own: 0.3, size: 0.85, lights: 3, soft: 0.75 }),
  made('Veils', 'Like far northern lights', { ...KINDS.veil, own: 0.3, size: 0.8, soft: 0.7 }),
  made('Color field', 'Colors flow into each other', { ...KINDS.field, bright: 0.44, pulse: 0.55, own: 0.35, size: 0.8, soft: 0.9, lights: 5 }),
  made('Water light', 'Sun on the floor of a pool', { ...KINDS.water, own: 0.3, size: 1, lights: 2, soft: 1, bright: 0.44, pulse: 0.55 }),
].map(p => { p.s = { ...p.s, ...(p.name === 'Now' ? {} : { follow: 'tempo', fps: 60, attack: 16, glow: p.s.glow || 0.7, pulse: 0.32 }) }; return p; });

// Past these a light shows shapes or lines, which is what it must not do.
const LIMITS = {
  lamps: { size: [0.42, 1.2], soft: [0.25, 1] },
  cover: { soft: [0.3, 1], size: [0.55, 1.2], lights: [1, 6], uneven: [0, 0.1], stretch: [0, 1] },
  veil: { soft: [0.3, 1], size: [0.55, 1.2], lights: [1, 7], uneven: [0, 0.08], stretch: [0, 1.5] },
  field: { size: [0.4, 1.2], lights: [2, 8], uneven: [0, 0.2], stretch: [0, 1] },
  water: { size: [0.7, 1.4], lights: [1, 5], uneven: [0, 0.1], stretch: [0, 0.8], soft: [0.4, 1] },
};
const range = (kind, f) => LIMITS[kind]?.[f[0]] || [f[2], f[3]];
const get = (s, key) => key.startsWith('share') && key.length === 6 ? s.share[key[5]] : s[key];
const put = (s, key, v) => key.startsWith('share') && key.length === 6 ? { ...s, share: s.share.map((x, i) => i === +key[5] ? v : x) } : { ...s, [key]: v };
const same = (a, b) => FIELDS.every(f => Math.abs(get(a, f[0]) - get(b, f[0])) < 1e-6) && a.kind === b.kind && a.follow === b.follow && a.fps === b.fps;

/** The settings as the shader gets them: the main slider for the pulse works on three of them. */
function resolve(s) {
  return { ...s, pulse: s.pulse * s.amount, grow: s.grow * s.amount, glow: Math.min(1, s.glow * s.amount), bright: s.bright + s.pulse * REST * (1 - s.amount) };
}
/** And for the pulse: light and sound meet for what one listens with. */
function timed(s, delay) {
  return s.follow === 'level' ? s : { ...s, wait: Math.max(0, delay), ahead: Math.max(0, -delay) };
}

const FIRST_LINE = 'Player lab settings, version 1';
function toText(name, s, timing) {
  const n = v => String(+(+v).toFixed(4));
  return [FIRST_LINE, `name = ${name}`, `kind = ${s.kind}`, `follow = ${s.follow}`, `fps = ${s.fps}`,
    ...FIELDS.map(([key]) => `${key} = ${n(get(s, key))}`), `speakers = ${timing.speakers} ms`, `headphones = ${timing.headphones} ms`].join('\n');
}
/** Gives { name, s, timing } or { error } in words for the person. */
function fromText(text) {
  if (!text.includes('Player lab settings')) return { error: 'This is not a settings text. It has to begin with “' + FIRST_LINE + '”.' };
  const got = {};
  for (const line of text.split(/\r?\n/)) { const m = line.match(/^\s*(\w+)\s*=\s*(.+?)\s*$/); if (m) got[m[1]] = m[2]; }
  if (!KIND_NAMES[got.kind]) return { error: 'The line “kind” is missing or unknown.' };
  let s = { ...PRESETS[0].s, kind: got.kind };
  const missing = [];
  for (const f of FIELDS) {
    const [key, name] = f, [lo, hi] = range(got.kind, f), v = parseFloat(got[key]);
    if (!Number.isFinite(v)) { missing.push(name); continue; }
    s = put(s, key, Math.min(hi, Math.max(lo, v)));
  }
  if (missing.length) return { error: 'These values are missing: ' + missing.join(', ') + '. Copy the whole text.' };
  s.lights = Math.round(s.lights);
  s.follow = FOLLOWS.some(f => f[0] === got.follow) ? got.follow : 'level';
  s.fps = +got.fps === 60 ? 60 : 30;
  const when = v => Math.round(Math.min(TIMING[1], Math.max(TIMING[0], parseFloat(v) || 0)));
  return { name: (got.name || 'Pasted').slice(0, 40), s, timing: { speakers: when(got.speakers), headphones: when(got.headphones) } };
}
if (typeof module !== 'undefined') module.exports = { range, MAIN, ADVANCED, FIELDS, PRESETS, FOLLOWS, KIND_NAMES, TIMING, get, put, same, resolve, timed, toText, fromText };
