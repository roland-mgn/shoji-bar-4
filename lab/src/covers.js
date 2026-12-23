'use strict';
// Made-up covers: colorful, nearly grey, one color, very dark, very bright.

const COVERS = [
  { name: 'Colorful', title: 'Paper lanterns', by: 'Northern Quiet', paint(c, n) {
    const k = n / 40;
    c.fillStyle = 'rgb(104 66 180)'; c.fillRect(0, 0, n, n);
    c.fillStyle = 'rgb(30 128 150)'; c.beginPath(); c.moveTo(0, 0); c.lineTo(34 * k, 0); c.lineTo(0, 34 * k); c.fill();
    c.fillStyle = 'rgb(226 74 92)'; c.beginPath(); c.moveTo(0, n);
    for (let x = 0; x <= 40; x += 0.5) c.lineTo(x * k, (26 + 4 * Math.sin(x / 6)) * k);
    c.lineTo(n, n); c.fill();
    c.fillStyle = 'rgb(255 176 88)'; c.beginPath(); c.arc(28 * k, 12 * k, 9 * k, 0, 7); c.fill();
  } },
  { name: 'Nearly grey', title: 'Concrete garden, second version for strings', by: 'Halden Row', paint(c, n) {
    const g = c.createLinearGradient(0, 0, n, n); g.addColorStop(0, '#8d9094'); g.addColorStop(1, '#4b4d50');
    c.fillStyle = g; c.fillRect(0, 0, n, n);
    ['#a9aaa8', '#6d7074', '#c3c1bc', '#36383b'].forEach((f, i) => { c.fillStyle = f; c.fillRect(n * (0.12 + i * 0.2), n * (0.62 - i * 0.12), n * 0.15, n * (0.38 + i * 0.12)); });
  } },
  { name: 'One color', title: 'Ultramarine', by: 'Vera Lind', paint(c, n) {
    c.fillStyle = '#1f3fd1'; c.fillRect(0, 0, n, n);
    c.fillStyle = '#2f55f0'; c.beginPath(); c.arc(n * 0.5, n * 1.02, n * 0.58, 0, 7); c.fill();
    c.fillStyle = '#17309f'; c.beginPath(); c.arc(n * 0.5, n * 1.14, n * 0.46, 0, 7); c.fill();
  } },
  { name: 'Very dark', title: 'After the last train', by: 'Mono Harbor', paint(c, n) {
    c.fillStyle = '#07080b'; c.fillRect(0, 0, n, n);
    const g = c.createRadialGradient(n * 0.72, n * 0.7, 0, n * 0.72, n * 0.7, n * 0.42); g.addColorStop(0, '#7a3416'); g.addColorStop(1, '#07080b00');
    c.fillStyle = g; c.fillRect(0, 0, n, n);
    c.fillStyle = '#12161f'; for (let i = 0; i < 6; i++) c.fillRect(n * i / 6, n * (0.5 + 0.07 * ((i * 5) % 4)), n / 7, n);
  } },
  { name: 'Very bright', title: 'Salt and citrus', by: 'Isla Verano', paint(c, n) {
    c.fillStyle = '#fdf7dc'; c.fillRect(0, 0, n, n);
    c.fillStyle = '#ffe14d'; c.beginPath(); c.arc(n * 0.34, n * 0.4, n * 0.27, 0, 7); c.fill();
    c.fillStyle = '#ffc7d6'; c.fillRect(0, n * 0.74, n, n * 0.26);
    c.fillStyle = '#9fe8e4'; c.beginPath(); c.moveTo(n * 0.55, n * 0.74); c.lineTo(n * 0.78, n * 0.3); c.lineTo(n, n * 0.74); c.fill();
  } },
].map(c => {
  const big = document.createElement('canvas'); big.width = big.height = 256; c.paint(big.getContext('2d'), 256);
  const small = document.createElement('canvas'); small.width = small.height = 40;
  const s = small.getContext('2d', { willReadFrequently: true }); s.imageSmoothingQuality = 'high'; s.drawImage(big, 0, 0, 40, 40);
  const px = s.getImageData(0, 0, 40, 40).data;
  const four = picks(px);
  // `ensure_contrast` in the bar: the most colorful one, light enough for the black pill.
  let main = four.reduce((a, b) => colorful(b) >= colorful(a) ? b : a); const lum = 0.2126 * main[0] + 0.7152 * main[1] + 0.0722 * main[2];
  if (lum < 0.48) { const t = Math.min(0.65, Math.max(0, (0.62 - lum) / 0.62)); main = main.map(v => v + (1 - v) * t); }
  return { ...c, url: big.toDataURL('image/png'), colors: four.map(p => darkened(p).map(byte)), grid: coverGrid(px, 40, 40), accent: `rgb(${main.map(v => Math.round(v * 255)).join(' ')})` };
});

/** A bright and a dark wallpaper: the same sea at noon and at night. */
function wallpaper(dark) {
  const c = document.createElement('canvas'); c.width = 960; c.height = 540; const g = c.getContext('2d');
  const sky = g.createLinearGradient(0, 0, 0, 300);
  (dark ? ['#0a1230', '#1d3560', '#5a5f86'] : ['#5fb4ea', '#aedcf5', '#fff3d6']).forEach((f, i) => sky.addColorStop(i / 2, f));
  g.fillStyle = sky; g.fillRect(0, 0, 960, 300);
  g.fillStyle = dark ? '#f3ead2' : '#ffffff'; g.beginPath(); g.arc(650, dark ? 120 : 150, dark ? 34 : 46, 0, 7); g.fill();
  const hills = [[dark ? '#1b2a4c' : '#7fb6cf', 250, 40], [dark ? '#12203d' : '#4d93ad', 270, 26]];
  for (const [f, y, h] of hills) { g.fillStyle = f; g.beginPath(); g.moveTo(0, 310); for (let x = 0; x <= 960; x += 8) g.lineTo(x, y - h * Math.sin(x / 130 + h) - 12 * Math.sin(x / 47)); g.lineTo(960, 310); g.fill(); }
  const sea = g.createLinearGradient(0, 296, 0, 540);
  (dark ? ['#27406b', '#0b1a33', '#050c1b'] : ['#7fd0dc', '#2ba3bf', '#f3dfae']).forEach((f, i) => sea.addColorStop(i / 2, f));
  g.fillStyle = sea; g.fillRect(0, 296, 960, 244);
  for (let i = 0; i < 90; i++) { const y = 300 + 2.6 * i, w = 20 + some(i, 1) * 120; g.fillStyle = dark ? `rgb(243 234 210 / ${0.02 + 0.12 * some(i, 2)})` : `rgb(255 255 255 / ${0.08 + 0.3 * some(i, 2)})`; g.fillRect(650 - w / 2 + (some(i, 3) - 0.5) * (60 + i * 5), y, w, 1.6); }
  return c.toDataURL('image/jpeg', 0.9);
}
