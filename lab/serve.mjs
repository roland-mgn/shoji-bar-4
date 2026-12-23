// The lab on this computer, for this computer only: node serve.mjs, then http://localhost:8917
import http from 'node:http'; import { readFileSync } from 'node:fs';
const here = new URL('.', import.meta.url).pathname;
http.createServer((q, r) => {
  const name = q.url.split('?')[0].slice(1), song = /^songs\/s_[\w-]+\.json$/.test(name);
  if (name && !song) { r.statusCode = 404; r.end('Not here'); return; }
  r.setHeader('content-type', song ? 'application/json' : 'text/html; charset=utf-8'); r.setHeader('cache-control', 'no-store');
  try { r.end(readFileSync(here + (song ? name : 'out/lab.html'))); } catch { r.statusCode = 404; r.end('Not here'); }
}).listen(+process.env.PORT || 8917, 'localhost');
