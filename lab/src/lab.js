// The page: two players, the sliders, and what they remember.

const $ = s => document.querySelector(s), copyOf = v => JSON.parse(JSON.stringify(v));
const esc = t => String(t).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const KEY = 'player-lab-1', LETTER = ['A', 'B'];
// What the bar needs until it has heard something: pw-record asks for 20 ms, half a step more on average.
const LISTENING = 0.03;
const walls = [wallpaper(false), wallpaper(true)];
const tracks = RHYTHMS.map(r => new Track(r)), test = tracks.findIndex(t => t.hidden);
// Each song brings the colors of its own cover, shown as 25 soft fields.
const PLAIN = COVERS.length, FIRST = tracks.length;
SONGS.forEach(s => {
  const a = document.createElement('canvas'), b = document.createElement('canvas'); a.width = a.height = 5; b.width = b.height = 160;
  const g = a.getContext('2d'), h = b.getContext('2d'); s.show.forEach((c, i) => { g.fillStyle = `rgb(${c.join(' ')})`; g.fillRect(i % 5, Math.floor(i / 5), 1, 1); });
  h.imageSmoothingQuality = 'high'; h.drawImage(a, 0, 0, 160, 160);
  COVERS.push({ name: 'This song’s own colors', title: s.name, by: s.by, url: b.toDataURL(), colors: s.colors, grid: s.grid, accent: s.accent });
  tracks.push({ name: s.name, by: s.by, id: s.id, begins: s.begins, file: s.file, real: true, waiting: true });
});
const ownCover = i => i >= FIRST ? PLAIN + i - FIRST : -1;

// What undo goes back over, and what it leaves alone.
let doc = { sides: [0, 1].map(i => ({ name: PRESETS[i].name, base: copyOf(PRESETS[i].s), s: copyOf(PRESETS[i].s) })), sel: 1, timing: { speakers: -40, headphones: 120 }, mine: [] };
let view = { cover: 0, dark: false, track: 1, playing: !matchMedia('(prefers-reduced-motion:reduce)').matches, open: true, sound: false, out: 'speakers', shift: 0, at: 0 };
let blind = null, undo = [], redo = [], lastKey = '', lastAt = 0;

const live = [0, 1].map(i => {
  const root = document.querySelectorAll('.stage > div')[i];
  return { drive: new Drive(47, COVERS[0]), pulse: new Pulse(), island: new Island(root), frame: null, dirty: true, at: 0 };
});

// ---- changing things
function change(key, f) {
  const now = performance.now();
  if (key !== lastKey || now - lastAt > 900 || !undo.length) { undo.push(JSON.stringify(doc)); if (undo.length > 200) undo.shift(); }
  lastKey = key; lastAt = now; redo = [];
  f(); show(); keep();
}
function step(from, to) { if (!from.length) return; to.push(JSON.stringify(doc)); doc = JSON.parse(from.pop()); lastKey = ''; show(); keep(); }
function keep() { try { localStorage.setItem(KEY, JSON.stringify({ doc, view: { ...view, sound: false } })); } catch {} }
const side = () => doc.sides[doc.sel];
const nameOf = d => d.name + (same(d.s, d.base) ? '' : ', changed');
function say(t) { $('#said').textContent = t; }

// ---- sound
const audio = { ctx: null, src: null, zero: 0,
  play(t, at) {
    this.stop();
    const c = this.ctx ??= new AudioContext(), b = c.createBuffer(1, t.sound.length, SOUND), src = c.createBufferSource(), vol = c.createGain();
    c.resume(); b.copyToChannel(t.sound, 0); vol.gain.value = 0.6; src.buffer = b; src.loop = true; src.connect(vol).connect(c.destination);
    at = ((at % t.seconds) + t.seconds) % t.seconds; src.start(0, at); this.src = src; this.zero = c.currentTime - at; view.at = at;
  },
  stop() { if (this.src) { this.src.stop(); this.src.disconnect(); this.src = null; } },
};
function sounding() {
  const t = tracks[view.track], want = view.sound && view.playing && !t.real;
  if (want) { try { audio.play(t.ready(), view.at); } catch { view.sound = false; say('This browser did not let the page play sound.'); } } else audio.stop();
}

// ---- the song itself, in YouTube's own player. Only a page on this computer may show one.
const LOCAL = /^(localhost|127\.0\.0\.1)$/.test(location.hostname);
const tube = { player: null, ready: false, id: null, state: -1, asked: 0, tries: 0, began: false,
  begin() {
    if (!LOCAL) return;
    window.onYouTubeIframeAPIReady = () => { this.player = new YT.Player('tube', { host: 'https://www.youtube-nocookie.com', width: 480, height: 270, videoId: (this.id = tracks[view.track].id || SONGS[0].id), playerVars: { playsinline: 1, rel: 0 },
      events: { onReady: () => { this.ready = true; this.follow(); }, onStateChange: e => this.changed(e.data), onError: () => say('YouTube does not let this song play here. Pick another one.') } }); };
    const s = document.createElement('script'); s.src = 'https://www.youtube.com/iframe_api'; s.onerror = () => say('YouTube did not load. Check the internet connection and reload the page.'); document.head.append(s);
  },
  /** Makes the video do what the page says. */
  follow() {
    if (!this.ready) return;
    const t = tracks[view.track], p = this.player;
    if (!t.real) { if (this.state === 1 || this.state === 3) p.pauseVideo(); return; }
    if (view.quiet) p.mute(); else p.unMute();
    if (this.id !== t.id) { this.id = t.id; this.state = -1; this.began = false; this.tries = 0; if (view.playing && this.asked) this.load(); else p.cueVideoById(t.id); return; }
    if (view.playing && this.asked && this.state !== 1 && this.state !== 3) { if (this.began) p.playVideo(); else if (this.state === -1 && !this.tries) { p.playVideo(); this.watch(2500); } else this.load(); }
    if (!view.playing && (this.state === 1 || this.state === 3)) p.pauseVideo();
  },
  /** Starts the song, and once more if it hangs while loading. */
  load() {
    this.player.loadVideoById(this.id); this.watch(4000);
  },
  watch(ms) {
    const id = this.id; clearTimeout(this.late);
    this.late = setTimeout(() => { if (this.id === id && !this.began && view.playing && this.tries++ < 5) this.load(); }, ms);
  },
  /** Someone used the video's own buttons, or the song ended. */
  changed(state) {
    this.state = state; if (!tracks[view.track].real) return;
    if (state === 1) { this.asked = 1; this.began = true; if (/stays silent/.test($('#said').textContent)) say(''); if (!view.playing) { view.playing = true; show(); } }
    // While a video loads YouTube also says "paused", which nobody asked for.
    else if (state === 2 && view.playing && !this.began) { if (this.asked && this.tries++ < 5) setTimeout(() => this.follow(), 300); }
    else if (state === 2 && view.playing) { view.playing = false; show(); }
    else if (state === 0) { this.player.seekTo(0, true); this.player.playVideo(); }
    else if (state === 5 && view.playing && this.asked) this.follow();
  },
  get at() { return this.player.getCurrentTime() - tracks[view.track].begins; },
};
/** Your song is chosen, but its video is not playing: the light waits for it. */
const holding = () => LOCAL && !!tracks[view.track].real && tube.state !== 1;

// ---- hearing: what the bar would have heard by now
function hearing(l, s, t, at, warm) {
  const i = Math.floor(at * HEAR) - 1, late = l.frame === null ? 1e9 : i - l.frame;
  if (late < 0 || late > 30) {
    l.pulse = new Pulse();
    for (let j = i - (warm || late < 1e9 ? 600 : 0); j < i; j++) { l.pulse.hear(t.at(j), s); l.pulse.show(1 / HEAR, s); }
    l.frame = i; if (i >= 0 || t.loop) l.pulse.hear(t.at(i), s);
  } else while (l.frame < i) l.pulse.hear(t.at(++l.frame), s);
}
/** `fresh`: a new song, which the bar has never heard. */
function another(track, fresh = true) {
  const t = tracks[track]; if (view.track !== track) view.cover = track >= FIRST ? ownCover(track) : view.cover >= PLAIN ? 0 : view.cover; view.track = track;
  if (t.waiting) { fetch(t.file).then(r => r.json()).then(o => { tracks[track] = Object.assign(new Song(o), { name: t.name, by: t.by, id: t.id, begins: t.begins }); if (view.track === track) another(track); }).catch(() => say('The song’s numbers did not load. Reload the page to try again.')); }
  live.forEach(l => { l.frame = fresh ? null : l.frame; }); view.at = 0; sounding(); show(); if (LOCAL) tube.follow();
}

// ---- drawing
let last = performance.now(), warm = true;
function frame(now) {
  const real = (now - last) / 1000, dt = Math.min(0.1, real), t = tracks[view.track], cover = COVERS[view.cover], going = view.playing && !holding(); last = now;
  if (!t.waiting) {
    t.ready();
    if (going) view.at += real;
    if (LOCAL && t.real) { if (going) { const off = tube.at - view.at; view.at += Math.abs(off) > 0.15 ? off : off * 0.05; } }
    else if (t.real && view.at > t.seconds) { view.at = 0; live.forEach(l => { l.frame = null; }); }
    if (audio.src) { const off = audio.ctx.currentTime - audio.zero - view.at; view.at += Math.abs(off) > 0.08 ? off : off * 0.05; }
    const at = view.at + (t.real ? view.shift : 0) - LISTENING - (audio.src ? audio.ctx.baseLatency || 0 : 0);
    const long = t.real ? t.seconds : 214, shown = t.real ? Math.max(0, at) : view.at % 214;
    live.forEach((l, i) => {
      const d = doc.sides[i], s = timed(d.s, doc.timing[view.out]);
      if (going) { hearing(l, s, t, at, warm); l.quiet = false; }
      else if (!l.quiet) { l.pulse.quiet(); l.quiet = true; l.frame = null; }
      const due = l.drive.step(dt, null, going, cover, s, d => l.pulse.show(d, s));
      const moves = l.island.step(dt), size = innerWidth + ' ' + devicePixelRatio;
      if (size !== l.size) { l.size = size; l.dirty = true; }
      l.island.content(cover, going, shown, long, l.pulse.heard || [0, 0, 0, 0]);
      if (due || moves || l.dirty) { l.island.paint(d.s.kind, l.drive.params(resolve(d.s))); l.dirty = false; }
    });
    warm = false;
    const v = live[doc.sel].drive.now[0]; if ($('#timing').open) $('#flash').style.opacity = Math.max(0.05, (v - 0.3) / 0.6).toFixed(2);
  }
  if (now - weighed > 700) { weighed = now; weigh(); }
  requestAnimationFrame(frame);
}
let weighed = 0;
function weigh() {
  live.forEach((l, i) => {
    const el = $(`#tag${i} small`); if (!el || blind) return;
    const took = l.island.painter.took, fps = doc.sides[i].s.fps, heavy = took * fps > 25;
    el.textContent = heavy ? 'Heavy for your graphics' : '';
    el.title = took ? 'Time your graphics chip needs for the light alone' : 'This browser does not say how long a picture takes';
  });
}

/** A light as it is at one moment, for the small pictures. */
const small = new Painter(document.createElement('canvas'));
function still(s, cover, time = 61, beat = 0.55) {
  return pack({ ...resolve(s), colors: cover.colors, cover: cover.grid, past: Array.from({ length: 16 }, () => [beat, beat * 0.8, beat * 0.7, 0.3]), time, level: 1, fade: 0 });
}
function picture(canvas, s) {
  const w = canvas.width = 314, h = canvas.height = 136;
  small.begin(w, h); small.draw(s.kind, still(s, COVERS[view.cover]), { x: 0, y: 0, w, h }, w / WIDE, 0, 1);
  canvas.getContext('2d', { willReadFrequently: true }).drawImage(small.canvas, 0, 0);
}

// ---- the controls
function rowOf([key, name, lo, hi, by, , what]) {
  return `<div class="row" data-key="${key}" title="${what}"><label for="f-${key}">${name}</label><button hidden aria-label="Reset ${name}">Reset</button><output for="f-${key}"></output><input type="range" id="f-${key}" min="${lo}" max="${hi}" step="${by}"></div>`;
}
$('#main').innerHTML = MAIN.map(rowOf).join('');
$('#advanced').innerHTML = `<h3>How the pulse follows the music</h3><div class="pick" id="follow">${FOLLOWS.map(([k, n]) => `<button data-v="${k}">${n}</button>`).join('')}</div><small id="followhelp"></small>`
  + ADVANCED.map(([title, rows]) => `<h3>${title}</h3><div class="rows">${rows.map(rowOf).join('')}</div>`).join('')
  + `<h3>Pictures per second</h3><div class="pick" id="fps"><button data-v="30">30, as now</button><button data-v="60">60, smoother</button></div><small>60 takes about twice as much of your graphics.</small>`;
$('#out').innerHTML = [['speakers', 'Speakers'], ['headphones', 'Headphones']].map(([k, n]) => `<button data-v="${k}">${n}</button>`).join('');
$('#delay').min = TIMING[0]; $('#delay').max = TIMING[1];
$('#track').innerHTML = `<optgroup label="Your songs">${tracks.map((t, i) => t.real ? `<option value="${i}">${esc(t.name)}</option>` : '').join('')}</optgroup><optgroup label="Made-up rhythms">${tracks.map((t, i) => t.hidden || t.real ? '' : `<option value="${i}">${t.name}</option>`).join('')}</optgroup><option value="${test}" hidden>Timing test</option>`;
const slide = (el, v) => { el.value = v; el.style.setProperty('--at', (el.value - el.min) / (el.max - el.min) * 100 + '%'); };
const pressed = (box, v) => { for (const b of box.children) b.setAttribute('aria-pressed', b.dataset.v === String(v)); };
let drawn = '';
function show() {
  const d = side(), s = d.s, t = tracks[view.track];
  live.forEach((l, i) => { l.dirty = true; document.querySelectorAll('.stage')[i].style.background = `url(${walls[+view.dark]}) 50% 40%/cover`; });
  document.documentElement.style.setProperty('--frost', 31 / (devicePixelRatio || 1) + 'px');
  doc.sides.forEach((x, i) => {
    const el = $(`#tag${i}`), left = !blind || blind.first === i;
    el.innerHTML = blind ? `<b>${left ? 'First' : 'Second'}</b>` : `<b>${LETTER[i]}</b><span>${esc(nameOf(x))}</span><small></small>`;
    el.setAttribute('aria-pressed', !blind && i === doc.sel); el.disabled = !!blind;
    el.parentNode.classList.toggle('second', !!blind && !left); el.parentNode.classList.toggle('other', !blind && i !== doc.sel);
  });
  weigh();
  for (const id of ['tune', 'keep', 'timing', 'mine', 'versus']) $('#' + id).hidden = !!blind;
  $('#judge').hidden = !blind;
  $('#play').textContent = view.playing && !(LOCAL && t.real && !tube.asked) ? 'Pause' : 'Play'; $('#open').textContent = view.open ? 'Close the player' : 'Open the player';
  const heard = LOCAL && t.real ? !view.quiet : view.sound;
  $('#hear').textContent = heard ? 'Sound on' : 'Sound off'; $('#hear').setAttribute('aria-pressed', heard); $('#hear').disabled = !!t.real && !LOCAL;
  $('#hear').title = t.real && !LOCAL ? 'Your song plays in YouTube' : '';
  $('#wall').textContent = view.dark ? 'Bright wallpaper' : 'Dark wallpaper';
  $('#track').value = view.track; $('#lineup').hidden = LOCAL || !t.real || !!blind; $('#song').hidden = !LOCAL || !t.real;
  [...$('#covers').children].forEach((b, i) => { b.setAttribute('aria-pressed', i === Math.min(view.cover, PLAIN)); if (i === PLAIN) { b.hidden = !t.real; if (t.real) b.style.backgroundImage = `url(${COVERS[ownCover(view.track)].url})`; } });
  if (t.id) $('#video').href = `https://music.youtube.com/watch?v=${t.id}`;
  $('#tuning').textContent = nameOf(d); pressed($('#which'), doc.sel);
  $('#over').textContent = `Copy ${LETTER[doc.sel]} to ${LETTER[1 - doc.sel]}`; $('#copy').textContent = `Copy settings of ${LETTER[doc.sel]}`;
  $('#undo').disabled = !undo.length; $('#redo').disabled = !redo.length;
  for (const f of FIELDS) {
    const key = f[0], write = f[5], row = $(`[data-key=${key}]`), v = get(s, key), el = row.querySelector('input'); [el.min, el.max] = range(s.kind, f);
    slide(row.querySelector('input'), v); row.querySelector('output').textContent = write(v);
    row.querySelector('button').hidden = Math.abs(v - get(d.base, key)) < 1e-6;
    const off = key === 'vary' && s.kind !== 'lamps' || key === 'quiet' && s.follow !== 'level';
    row.classList.toggle('off', off); row.querySelector('input').disabled = off;
  }
  pressed($('#follow'), s.follow); pressed($('#fps'), s.fps); pressed($('#out'), view.out);
  $('#followhelp').textContent = FOLLOWS.find(f => f[0] === s.follow)[2];
  slide($('#delay'), doc.timing[view.out]); $('#delay').parentNode.querySelector('output').textContent = doc.timing[view.out] + ' ms';
  for (const id of ['#shift', '#shift2']) { slide($(id), view.shift); $(id).parentNode.querySelector('output').textContent = (view.shift > 0 ? '+' : '') + view.shift.toFixed(2) + ' s'; }
  $('#test').textContent = view.track === test && view.playing && view.sound ? 'Stop the test' : 'Start the test';
  presets();
}
function presets() {
  const list = [...PRESETS, ...doc.mine], now = view.cover + JSON.stringify(doc.mine);
  if (now !== drawn) {
    drawn = now;
    const card = (p, i) => `<div><button class="set" data-i="${i}" title="${esc(p.about || 'Load this preset')}"><canvas></canvas><b>${esc(p.name)}</b></button>${i < PRESETS.length ? '' : `<button class="drop" data-drop="${i - PRESETS.length}" aria-label="Delete ${esc(p.name)}">Delete</button>`}</div>`;
    const cards = list.map(card);
    $('#presets').innerHTML = cards.slice(0, PRESETS.length).join(''); $('#saved').innerHTML = cards.slice(PRESETS.length).join('');
    $('#none').hidden = doc.mine.length > 0; $('#mine summary').textContent = doc.mine.length ? `My presets (${doc.mine.length})` : 'My presets';
    document.querySelectorAll('#presets canvas, #saved canvas').forEach((c, i) => picture(c, list[i].s));
  }
  document.querySelectorAll('#presets .set, #saved .set').forEach((b, i) => b.setAttribute('aria-pressed', list[i].name === side().name && same(list[i].s, side().base)));
}
$('#covers').innerHTML = COVERS.slice(0, PLAIN + 1).map(c => `<button style="background-image:url(${c.url})" aria-label="${c.name} cover" title="${c.name}"></button>`).join('');

// ---- what the buttons do
const pick = i => { if (!blind && doc.sel !== i) { doc.sel = i; show(); keep(); } };
document.querySelectorAll('.side').forEach((el, i) => { el.onclick = () => pick(i); });
$('#which').onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v) pick(+v); };
const looks = f => { f(); show(); keep(); };
$('#play').onclick = () => {
  const first = LOCAL && tracks[view.track].real && !tube.asked;
  if (first && !tube.ready) { say('YouTube is still loading. Try again in a moment.'); return; }
  looks(() => { view.playing = first || !view.playing; if (LOCAL) tube.asked = 1; sounding(); }); if (LOCAL) tube.follow();
  if (first) setTimeout(() => { if (view.playing && holding()) say('If it stays silent, press play on the video itself.'); }, 9000);
};
$('#open').onclick = () => looks(() => { view.open = !view.open; live.forEach(l => l.island.go(view.open)); });
$('#hear').onclick = () => { looks(() => { if (LOCAL && tracks[view.track].real) view.quiet = !view.quiet; else { view.sound = !view.sound; sounding(); } }); if (LOCAL) tube.follow(); };
$('#wall').onclick = () => looks(() => { view.dark = !view.dark; });
$('#covers').onclick = e => { const i = [...$('#covers').children].indexOf(e.target.closest('button')); if (i >= 0) looks(() => { view.cover = i === PLAIN ? ownCover(view.track) : i; }); };
$('#track').onchange = e => { if (LOCAL) tube.asked = 1; another(+e.target.value); keep(); };
$('#next').onclick = () => {
  if (LOCAL) tube.asked = 1;
  const now = !!tracks[view.track].real, own = tracks.map((t, i) => i).filter(i => !tracks[i].hidden && !!tracks[i].real === now), at = own.indexOf(view.track);
  if (!now) view.cover = (view.cover + 1) % PLAIN;
  another(own[(at + 1) % own.length]);
  keep();
};
$('#presets').onclick = $('#saved').onclick = e => {
  const drop = e.target.closest('[data-drop]'), b = e.target.closest('.set');
  if (drop) return change('drop', () => { const [p] = doc.mine.splice(+drop.dataset.drop, 1); say(`Deleted ${p.name}. Undo brings it back.`); });
  if (!b) return;
  const p = [...PRESETS, ...doc.mine][+b.dataset.i];
  change('preset', () => { doc.sides[doc.sel] = { name: p.name, base: copyOf(p.s), s: copyOf(p.s) }; });
  if (+b.dataset.i >= PRESETS.length) say(`Loaded ${p.name} on ${LETTER[doc.sel]}.`);
};
$('#tune').addEventListener('input', e => { const key = e.target.closest('[data-key]')?.dataset.key; if (key) change(key + doc.sel, () => { side().s = put(side().s, key, +e.target.value); }); });
$('#tune').addEventListener('change', () => { lastKey = ''; });
$('#tune').addEventListener('click', e => {
  const key = e.target.closest('[data-key] button') && e.target.closest('[data-key]').dataset.key, v = e.target.closest('.pick button')?.dataset.v;
  if (key) change('reset', () => { side().s = put(side().s, key, get(side().base, key)); });
  if (v && e.target.closest('#follow')) change('follow', () => { side().s = { ...side().s, follow: v }; });
  if (v && e.target.closest('#fps')) change('fps', () => { side().s = { ...side().s, fps: +v }; });
});
$('#undo').onclick = () => step(undo, redo); $('#redo').onclick = () => step(redo, undo);
addEventListener('keydown', e => { if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z' && !/^(text|textarea)$/.test(e.target.type) && !blind) { e.preventDefault(); e.shiftKey ? step(redo, undo) : step(undo, redo); } });
$('#over').onclick = () => change('over', () => { doc.sides[1 - doc.sel] = copyOf(side()); live[1 - doc.sel].drive.time = live[doc.sel].drive.time; });
$('#name').onkeydown = e => { if (e.key === 'Enter') $('#store').click(); };
$('#store').onclick = () => {
  const name = $('#name').value.trim(); if (!name) { say('Give it a name first.'); $('#name').focus(); return; }
  change('save', () => {
    const p = { name, s: copyOf(side().s) }, i = doc.mine.findIndex(m => m.name === name);
    if (i >= 0) doc.mine[i] = p; else doc.mine.push(p);
    doc.sides[doc.sel] = { name, base: copyOf(p.s), s: copyOf(p.s) };
  });
  $('#name').value = ''; say(`Saved ${name}. Click it under My presets to load it.`);
};
$('#copy').onclick = async () => {
  const text = toText(nameOf(side()), side().s, doc.timing); $('#text').value = text;
  try { await navigator.clipboard.writeText(text); say(`Copied the settings of ${LETTER[doc.sel]}. Paste them to Claude.`); }
  catch { $('#mine').open = true; $('#text').focus(); $('#text').select(); say('The browser did not let the page copy. The text is selected: press Ctrl+C.'); }
};
$('#use').onclick = () => {
  const got = fromText($('#text').value); if (got.error) { say(got.error); return; }
  change('paste', () => { doc.sides[doc.sel] = { name: got.name, base: copyOf(got.s), s: got.s }; doc.timing = got.timing; }); say(`${LETTER[doc.sel]} now has these settings.`);
};
$('#out').onclick = e => { const v = e.target.closest('button')?.dataset.v; if (v) looks(() => { view.out = v; }); };
$('#delay').oninput = e => change('delay' + view.out, () => { doc.timing = { ...doc.timing, [view.out]: +e.target.value }; });
$('#test').onclick = () => {
  if (view.track === test) { view.track = view.before ?? 1; view.sound = false; another(view.track); return; }
  view.before = tracks[view.track].real ? 1 : view.track; view.sound = true; view.playing = true; another(test);
  if (side().s.follow === 'level') say('This light uses the pulse “As now”, which has no timing. Choose another pulse under More settings.');
};
for (const id of ['#shift', '#shift2']) $(id).oninput = e => looks(() => { view.shift = +e.target.value; });
$('#start').onclick = () => {
  const m = $('#from').value.trim().match(/^(?:(\d+):)?(\d+(?:\.\d+)?)$/); if (!m) { $('#fromhelp').textContent = 'Write it like 1:20.'; return; }
  looks(() => { view.at = (+(m[1] || 0)) * 60 + +m[2]; view.playing = true; live.forEach(l => { l.frame = null; }); warm = true; });
};

// ---- blind
function shuffle() {
  $('#sides').classList.add('away');
  setTimeout(() => {
    blind.first = Math.random() < 0.5 ? 0 : 1; blind.picked = null;
    // Both begin at a new moment, so that no light one was watching gives it away.
    const time = Math.random() * 900; live.forEach(l => { l.drive.time = time; }); show(); ask(); $('#sides').classList.remove('away');
  }, 280);
}
function ask() {
  const n = blind.score, tally = n[0] + n[1] + n[2] ? `<p>So far: ${LETTER.map((l, i) => `${l} (${esc(nameOf(doc.sides[i]))}) ${n[i]}`).join(', ')}, no difference ${n[2]}.</p>` : '';
  $('#judge').innerHTML = blind.picked === null
    ? '<h2>Which do you like better?</h2><p>The two versions have been shuffled. Change the song or the cover while you look.</p><div class="line"><button class="strong" data-p="0">First</button><button class="strong" data-p="1">Second</button><button data-p="2">No difference</button><button data-p="end">Stop</button></div>'
    : `<h2>${blind.picked === 2 ? 'No difference for you' : `You picked ${LETTER[blind.picked]}: ${esc(nameOf(doc.sides[blind.picked]))}`}</h2><p>First was ${LETTER[blind.first]}, ${esc(nameOf(doc.sides[blind.first]))}. Second was ${LETTER[1 - blind.first]}, ${esc(nameOf(doc.sides[1 - blind.first]))}.</p>${tally}<div class="line"><button class="strong" data-p="again">Once more</button><button data-p="end">Back to tuning</button></div>`;
}
$('#blind').onclick = () => { blind = { first: 0, picked: null, score: [0, 0, 0] }; show(); $('#judge').innerHTML = ''; shuffle(); };
$('#judge').onclick = e => {
  const p = e.target.closest('button')?.dataset.p; if (!p) return;
  if (p === 'end') { blind = null; show(); return; }
  if (p === 'again') { shuffle(); return; }
  blind.picked = p === '2' ? 2 : p === '0' ? blind.first : 1 - blind.first; blind.score[blind.picked]++; ask();
};

// ---- start
function begin(saved) {
  try { saved = saved?.doc ? saved : JSON.parse(localStorage.getItem(KEY)) || saved; } catch {}
  if (saved?.doc) {
    const good = d => d?.s && KIND_NAMES[d.s.kind] && FIELDS.every(f => Number.isFinite(get(d.s, f[0])));
    if (saved.doc.sides?.every(good)) doc = { ...doc, ...saved.doc, mine: (saved.doc.mine || []).filter(good) };
    view = { ...view, ...saved.view, sound: false, quiet: false, open: true, at: 0 };
    if (!tracks[view.track] || tracks[view.track].hidden) view.track = 1;
    if (!COVERS[view.cover]) view.cover = 0;
  }
  // Your songs first, also for who was here before they were.
  if (!view.songs && SONGS.length) { view.songs = true; view.track = FIRST; view.cover = PLAIN; }
  live.forEach(l => { l.drive = new Drive(47, COVERS[view.cover]); });
  if (tracks[view.track].waiting) another(view.track); else show();
  tube.begin(); last = performance.now(); requestAnimationFrame(frame);
}
window.claude?.hot?.snapshot?.(() => ({ doc, view }));
window.playerLab = { tube, Drive, Pulse, timed, resolve, pack, still, live, tracks, covers: COVERS, presets: PRESETS, fields: FIELDS, put, get, range, Painter, get doc() { return doc; }, get view() { return view; }, show, fromText };
if (window.claude?.hot?.ready) window.claude.hot.ready(begin); else begin(window.claude?.hot?.data);
