// Captures each chapter of the live landing as the picture shown without it, into public/posters.
// Run after a build (it serves dist); build again afterwards so dist carries the new pictures.
import { createServer } from 'node:http';
import { mkdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chrome, sleep } from './cdp.mjs';

const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.join(site, 'dist');
const out = path.join(site, 'public', 'posters');
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.wasm': 'application/wasm', '.json': 'application/json', '.svg': 'image/svg+xml', '.webp': 'image/webp', '.woff2': 'font/woff2', '.ttf': 'font/ttf' };

const server = createServer((req, res) => {
  let file = path.join(dist, decodeURIComponent(new URL(req.url, 'http://x').pathname));
  if (!file.startsWith(dist)) return res.writeHead(403).end();
  try {
    if (statSync(file).isDirectory()) file = path.join(file, 'index.html');
    res.writeHead(200, { 'content-type': TYPES[path.extname(file)] ?? 'application/octet-stream' }).end(readFileSync(file));
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://127.0.0.1:${server.address().port}`;

const c = await chrome({ width: 1440, height: 900, webgl: true });
await c.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
await c.js("localStorage.removeItem('spatil.scene'); localStorage.removeItem('spatil.orb')");
await c.go(`${base}/?webgl`);
if (!(await c.until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.error('posters: the live scene did not start');
  await c.close();
  server.close();
  process.exit(1);
}
// The picture sits beside its card, so the card and the page's furniture stay out of it.
await c.js(`(() => {
  const s = document.createElement('style');
  s.textContent = '[data-chapter-card], .counter, .corner-scene, .wordmark, .aside, [data-topbar], .orb-root, .live-on { visibility: hidden !important; }';
  document.head.append(s);
})()`);

// The chapter's panes, with room around them, at the page's 16:10; `close` is tight around those in front.
function frameChapter(n, close) {
  const boxes = [...document.querySelectorAll('[data-world] > .pane')]
    .filter((e) => e.dataset.chapter === String(n) && e.dataset.kind !== 'chapter' && !e.hidden && e.style.visibility !== 'hidden')
    .filter((e) => !close || (Number(e.style.opacity || 1) > 0.5 && !['far', 'lead'].includes(e.dataset.kind)))
    .map((e) => e.getBoundingClientRect());
  // What isn't a pane of the scene: the two monitors, and the control centre's open card.
  if (document.querySelector('[data-landing]').dataset.chapter === 'screens') boxes.push(document.querySelector('[data-desk]').getBoundingClientRect());
  if (document.documentElement.dataset.familiarLive) boxes.push({ left: 1028, top: 367, right: 1408, bottom: 876 });
  const [vw, vh] = [innerWidth, innerHeight];
  if (!boxes.length) return { x: 0, y: 0, width: vw, height: vh };
  const l = Math.min(...boxes.map((b) => b.left));
  const r = Math.max(...boxes.map((b) => b.right));
  const t = Math.min(...boxes.map((b) => b.top));
  const b = Math.max(...boxes.map((b) => b.bottom));
  const room = close ? 1.1 : 1.3;
  let w = Math.max((r - l) * room, ((b - t) * room * 16) / 10, close ? vw / 3 : vw / 2);
  w = Math.min(w, vw, (vh * 16) / 10);
  const h = (w * 10) / 16;
  const clamp = (v, lo, hi) => Math.min(Math.max(v, lo), hi);
  // The capture clip is in page coordinates, not the viewport's.
  return { x: clamp((l + r) / 2 - w / 2, 0, vw - w), y: scrollY + clamp((t + b) / 2 - h / 2, 0, vh - h), width: w, height: h };
}

mkdirSync(path.join(out, 'small'), { recursive: true });
const slugs = await c.js("[...document.querySelectorAll('section.stop')].map((s) => s.id)");
for (let n = 0; n < slugs.length; n++) {
  await c.js(`scrollTo({ top: ${n + 1} * innerHeight, behavior: 'instant' })`);
  await sleep(['familiar', 'ask'].includes(slugs[n]) ? 6000 : 3200);
  const file = path.join(out, `${slugs[n]}.webp`);
  const small = await c.js(`(${frameChapter})(${n}, true)`);
  await c.capture(path.join(out, 'small', `${slugs[n]}.webp`), 'webp', 82, { ...small, scale: 512 / small.width });
  // The first chapter is the flat page itself, which needs no picture without the live scene.
  if (n === 0) continue;
  await c.capture(file, 'webp', 80, await c.js(`(${frameChapter})(${n})`));
  console.log(`${slugs[n]}.webp ${Math.round(statSync(file).size / 1024)} KiB`);
}
if (c.errors.length) console.error('console errors:', c.errors);
await c.close();
server.close();
process.exit(c.errors.length ? 1 : 0);
