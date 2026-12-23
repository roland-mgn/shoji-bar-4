const LIST = [
  { name: 'Now', kind: 'lamps', what: 'What the bar draws today, rebuilt from its own code: five lamps that come up, drift and go out. In some moments you can still make out round shapes.', fit: 'Almost there', cost: 0.046 },
  { name: 'Cover light', kind: 'cover', what: 'The cover itself, so blurred that only its colors are left. Three copies turn slowly at different speeds, and light wanders over them. This is how Apple Music does it.', fit: 'Best. Real colors of the cover, lying next to each other as they do there, with no shapes and no stripes', cost: 0.108, from: [['Apple’s background, recovered', 'https://github.com/frs0n/MusicFlow'], ['Kawarp', 'https://github.com/better-lyrics/kawarp']] },
  { name: 'Softer lamps', kind: 'lamps', change: { lights: 6, size: 0.56, vary: 0.3, grow: 0.12, bright: 0.46, pulse: 0.46, own: 0.6, drift: 1, soft: 0.6, uneven: 0.11, stretch: 0.8, blend: 1, text: 0.25, attack: 20 }, what: 'Your lamps, but each one long rather than round, of its own size, and seen through less even glass. Colors stay clean where they meet.', fit: 'Very good, and closest to what you know', cost: 0.056, from: [['OKLab color mixing', 'https://bottosson.github.io/posts/oklab/']] },
  { name: 'Veils', kind: 'veil', what: 'No single lights at all. Light and dark drift like northern lights far out of focus, and bend each other.', fit: 'Good. Calm and wide, but the glass is often lit all over', cost: 0.062, from: [['Bending noise with noise', 'https://iquilezles.org/articles/warp/'], ['Android’s media player', 'https://github.com/aosp-mirror/platform_frameworks_base/blob/android14-release/packages/SystemUI/animation/src/com/android/systemui/surfaceeffects/turbulencenoise/TurbulenceNoiseShader.kt']] },
  { name: 'Color field', kind: 'field', change: { bright: 0.42, pulse: 0.55 }, what: 'The whole glass glows, and the cover’s colors flow into each other around wandering points. Designers call it a mesh gradient.', fit: 'Fair. Very even, so less like real lamps', cost: 0.063, from: [['A flowing gradient, explained', 'https://alexharri.com/blog/webgl-gradients'], ['Paper Shaders', 'https://github.com/paper-design/shaders']] },
  { name: 'Water light', kind: 'water', what: 'Sunlight on the floor of a pool, through frosted glass.', fit: 'Weak. It shows the stripes you rejected, unless it is so soft that it looks like the others', cost: 0.050, from: [['Light through water', 'https://medium.com/@evanwallace/rendering-realtime-caustics-in-webgl-2a99a29a0b2c']] },
];
const OUT = [
  ['Real fluid', 'https://github.com/PavelDoGreat/WebGL-Fluid-Simulation', 'Music that stirs ink. It has to remember the last picture, and the bar’s shaders cannot. It also needs about 20 rounds of calculation for every picture.'],
  ['Bars, waves and particles', 'https://github.com/karlstav/cava', 'cava, Plasma’s Kurve, Milkdrop. All are shapes you can see, which you ruled out. Your bar already measures sound as Milkdrop does: against how loud it usually is.'],
  ['Northern lights in 3D', 'https://godotshaders.com/shader/volumetric-aurora-borealis-with-polar-reflection/', 'It walks through the light many times for every pixel. Through this much blur you would see Veils.'],
  ['Blurring the full cover for every picture', 'https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/post-processing-effects-on-mobile-optimization-and-alternatives', 'Not needed: 25 colors from the cover give the same softness almost for free.'],
];
const LINKS = [
  ['Taking apart Apple Music’s gradient', 'https://www.aadishv.dev/music'], ['Apple Music style backgrounds, open source (AMLL)', 'https://github.com/amll-dev/applemusic-like-lyrics'],
  ['Beats in Better Lyrics Shaders', 'https://github.com/better-lyrics/shaders/blob/HEAD/contents/lib/bassOnset.ts'], ['Loudness in projectM', 'https://github.com/projectM-visualizer/projectm/blob/master/src/libprojectM/Audio/Loudness.cpp'],
  ['Milkdrop authoring guide', 'https://www.geisswerks.com/milkdrop/milkdrop_preset_authoring.html'], ['How cava smooths sound', 'https://github.com/karlstav/cava/blob/master/CAVACORE.md'],
  ['Sound and picture timing, ITU-R BT.1359', 'https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1359-1-199811-I!!PDF-E.pdf'], ['Loudness as we hear it, ITU-R BS.1770', 'https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.1770-5-202311-I!!MSW-E.docx'],
  ['Rise and fall times in FastLED', 'https://fastled.io/docs/d1/d9a/audio__reactive_8h_source.html'], ['Removing color bands with noise', 'https://pixelmager.github.io/linelight/banding'],
  ['Color bands, and how not to fix them', 'https://blog.frost.kiwi/GLSL-noise-and-radial-gradient/'], ['Safe flashing, W3C', 'https://www.w3.org/WAI/WCAG22/Understanding/three-flashes-or-below-threshold.html'],
  ['Dynamic Music Pill for GNOME', 'https://github.com/Andbal23/dynamic-music-pill'], ['Dropbeat for GNOME', 'https://www.omgubuntu.co.uk/2026/08/dropbeat-music-controller-gnome-extension'],
  ['Kurve for Plasma', 'https://github.com/luisbocanegra/kurve'], ['Wallpaper Engine and sound', 'https://docs.wallpaperengine.io/en/scene/scenescript/tutorial/audio.html'],
];
const $ = s => document.querySelector(s), link = ([t, u]) => `<a href="${u}">${t}</a>`;
$('#kinds').innerHTML = LIST.map(k => `<article><div class="stage"><div></div></div><div class="say"><h2>${k.name}</h2><p>${k.what}</p><dl><dt>Fit</dt><dd>${k.fit}</dd><dt>Weight</dt><dd><i class="cost" style="width:${k.cost * 900}px"></i>${k.cost.toFixed(2)} ms a picture</dd>${k.from ? `<dt>From</dt><dd>${k.from.map(link).join(', ')}</dd>` : ''}</dl></div></article>`).join('');
$('#out').innerHTML = OUT.map(([t, u, w]) => `<li>${link([t, u])}. ${w}</li>`).join('');
$('#links').innerHTML = LINKS.map(l => `<li>${link(l)}</li>`).join('');

const walls = [wallpaper(false), wallpaper(true)];
const state = { cover: 0, track: 1, dark: false, playing: true, at: 0 };
const lights = LIST.map((k, i) => ({ s: { ...KINDS[k.kind], ...k.change }, drive: new Drive(47, COVERS[0]), player: new Player(document.querySelectorAll('.stage > div')[i]), stage: document.querySelectorAll('.stage')[i], seen: true }));
const watch = new IntersectionObserver(es => es.forEach(e => { lights[[...document.querySelectorAll('.stage')].indexOf(e.target)].seen = e.isIntersecting; }));
lights.forEach(l => watch.observe(l.stage));

function show() {
  $('.covers').innerHTML = COVERS.map((c, i) => `<button style="background-image:url(${c.url})" aria-label="${c.name}" title="${c.name}" aria-pressed="${i === state.cover}"></button>`).join('');
  lights.forEach(l => { l.stage.style.backgroundImage = `url(${walls[+state.dark]})`; });
  $('#wall').textContent = state.dark ? 'Bright wallpaper' : 'Dark wallpaper';
  $('#play').textContent = state.playing ? 'Pause' : 'Play';
  document.documentElement.style.setProperty('--frost', 31 / (window.devicePixelRatio || 1) + 'px');
}
$('.covers').onclick = e => { const i = [...$('.covers').children].indexOf(e.target.closest('button')); if (i >= 0) { state.cover = i; show(); } };
$('#rhythm').innerHTML = TRACKS.map((t, i) => `<option value="${i}"${i === state.track ? ' selected' : ''}>${t.name}</option>`).join('');
$('#rhythm').onchange = e => { state.track = +e.target.value; };
$('#wall').onclick = () => { state.dark = !state.dark; show(); };
$('#play').onclick = () => { state.playing = !state.playing; show(); };
show();
let last = performance.now();
function frame(now) {
  const dt = Math.min(0.1, (now - last) / 1000); last = now;
  if (state.playing) state.at += dt;
  const track = TRACKS[state.track], cover = COVERS[state.cover], heard = state.playing ? heardAt(track, state.at) : [0, 0, 0, 0];
  for (const l of lights) {
    if (!l.seen && l.once) continue;
    const due = l.drive.step(dt, heard, state.playing, cover, l.s);
    l.player.content(cover, state.playing, state.at % 214, 214);
    if (due || !l.once) { l.player.paint(l.s, l.drive.params(l.s)); l.once = true; }
  }
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
