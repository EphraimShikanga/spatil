// Drives the Atlas, the roadmap, the changelog and the feature pages in headless Chrome: the field of
// tiles, the camera turning to the roadmap, what a tile says, its page, and the plain lists without motion.
// node tools/atlas.mjs BASE_URL [screenshot_dir]
import path from 'node:path';
import { chrome, sleep } from './cdp.mjs';

const [base, shots] = process.argv.slice(2);
const c = await chrome({ webgl: true });
const { send, js, until, key, mouse, errors } = c;
const shot = async (name) => {
  if (shots) await c.capture(path.join(shots, `${name}.png`));
};
const checks = {};
const notes = {};
const check = (name, ok, note) => {
  checks[name] = !!ok;
  if (!ok && note !== undefined) notes[name] = note;
};
const size = (width, height) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
const motion = (value) => send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value }] });
const on = () => until("document.documentElement.dataset.atlas === 'on'", 60000);
// Where each status stands on the screen: how many tiles show, their mean height on screen and size.
const field = () => js(`(() => {
  const out = {};
  for (const t of document.querySelectorAll('[data-atlas-world] .tile')) {
    const s = [...t.classList].find((k) => k.startsWith('s-')).slice(2);
    const b = t.getBoundingClientRect();
    out[s] = out[s] || { n: 0, shown: 0, y: 0, w: 0, inside: true };
    const o = out[s];
    o.n++;
    if (t.style.visibility !== 'visible') continue;
    o.shown++;
    o.y += (b.top + b.bottom) / 2;
    o.w = Math.max(o.w, b.width);
    if (b.left < 0 || b.right > innerWidth || b.bottom > innerHeight) o.inside = false;
  }
  for (const o of Object.values(out)) o.y = Math.round(o.y / Math.max(1, o.shown));
  return out;
})()`);
const centre = (sel) => js(`(() => { const b = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
const wheel = async (dy) => {
  await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 720, y: 450, deltaX: 0, deltaY: dy });
  await sleep(2200);
};
const labels = (kind) => js(`[...document.querySelectorAll("[data-label='${kind}']")].map((e) => { const b = e.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top, on: e.style.visibility === 'visible' && Number(e.style.opacity || 1) > 0.5 && b.left + b.width / 2 > 0 && b.left + b.width / 2 < innerWidth }; })`);
const shown = (sel) => js(`[...document.querySelectorAll(${JSON.stringify(sel)})].filter((e) => e.style.visibility === 'visible').length`);

await motion('no-preference');
for (const [w, h] of [[1440, 900], [1888, 975], [1280, 760]]) {
  await size(w, h);
  await c.go(`${base}/atlas/`);
  await on();
  await sleep(2500);
  const f = await field();
  const all = Object.values(f);
  check(`Atlas at ${w}×${h}: every tile stands in the shot`, all.every((o) => o.shown === o.n && o.inside), f);
  check(`Atlas at ${w}×${h}: what works stands in front, the rest further back by how far off it is`, f.works.y > f.designed.y && f.designed.y > f.planned.y && f.planned.y > f.idea.y && f.works.w > f.idea.w * 2, f);
  check(`Atlas at ${w}×${h}: every chapter's name shows, and no status word`, (await shown("[data-label='atlas']")) === (await js("document.querySelectorAll(\"[data-label='atlas']\").length")) && !(await shown("[data-label='roadmap']")) && !/\b(Works|Designed|Planned)\b/.test(await js("document.querySelector('.world').innerText")));
  if (w === 1440) await shot('atlas');
}

await size(1440, 900);
await c.go(`${base}/atlas/`);
await on();
await sleep(2500);
const level = "a.tile[href='/features/level/']";
await mouse('mouseMoved', ...(await centre(level)), { buttons: 0 });
await sleep(200);
check('pointing at a tile says what it is', await js("!document.querySelector('[data-atlas-says]').hidden && document.querySelector('[data-atlas-says] b').textContent === 'The volume display'"));
await shot('atlas-says');
const [lx, ly] = await centre(level);
await mouse('mousePressed', lx, ly, { button: 'left', buttons: 1, clickCount: 1 });
await mouse('mouseReleased', lx, ly, { button: 'left', buttons: 0, clickCount: 1 });
await sleep(1400);
const big = await js(`(() => { const t = document.querySelector(${JSON.stringify(level)}); const b = t.getBoundingClientRect(); return { on: t.classList.contains('presented'), w: b.width, more: t.querySelector('.more').getClientRects().length > 0, path: location.pathname }; })()`);
check('a click brings the tile forward at reading size, with a way to its page', big.on && big.w > 300 && big.more && big.path === '/atlas/', big);
await shot('atlas-presented');
const [px, py] = await centre(level);
await mouse('mousePressed', px, py, { button: 'left', buttons: 1, clickCount: 1 });
await mouse('mouseReleased', px, py, { button: 'left', buttons: 0, clickCount: 1 });
check('a second click opens its page', await until("location.pathname === '/features/level/' && document.querySelector('h1')?.textContent === 'The volume display'", 8000));
check('the scene leaves with the page', await js("!('atlas' in document.documentElement.dataset) && !document.querySelector('[data-atlas-canvas]')"));
await js('history.back()');
check('and back to the Atlas', (await until("location.pathname === '/atlas/'", 6000)) && (await on()));

await c.go(`${base}/atlas/`);
await on();
await sleep(2500);
const front = await field();
await wheel(120);
const designed = await field();
check('the wheel walks in: what works fades behind, and the designed row comes up to the front', designed.works.shown === 0 && designed.designed.w > front.designed.w * 1.6 && designed.designed.inside, designed);
await wheel(120);
await wheel(120);
const ideas = await field();
check('and on to the ideas, as near as what works stood', ideas.planned.shown === 0 && ideas.idea.shown === ideas.idea.n && ideas.idea.w > front.works.w * 0.8 && ideas.idea.inside, ideas);
await shot('atlas-ideas');
check('the chapter names come along', (await labels('atlas')).every((l) => l.on && l.y > ideas.idea.y));
await key('Escape');
await sleep(2200);
check('Esc walks back to the front', (await field()).works.shown === front.works.n);
await key('ArrowRight');
await sleep(900);
await key('ArrowDown');
await sleep(1200);
const chosen = await js("document.querySelector('.tile.chosen')?.dataset.chapter");
check('the keys come up to a chapter and go in', chosen === 'space' && (await js("!document.querySelector('[data-atlas-says]').hidden")), chosen);
const first = await js("document.querySelector('.tile.chosen').dataset.name");
await key('ArrowRight');
await sleep(900);
const next = await js("document.querySelector('.tile.chosen')?.dataset.name");
check('the arrows move between its tiles', next && next !== first, [first, next]);
await key('Enter');
await sleep(1200);
check('Enter brings the tile forward', await js("document.querySelector('.tile.chosen.presented') !== null"));
for (let i = 0; i < 3; i++) {
  await key('Escape');
  // Without a graphics card each step out takes a while to draw.
  await sleep(1500);
}
check('Esc steps back out to the whole field', await js("!document.querySelector('.tile.chosen, .tile.presented')"));

await js("document.querySelector('.pick-open').click()");
await sleep(300);
check('the chapter picker opens on the chosen chapter', await js("!document.querySelector('[data-atlas-menu]').hidden && document.activeElement.dataset.chapter === ''"));
await shot('atlas-pick');
await key('ArrowDown');
await key('ArrowDown');
check('its arrows move through the chapters', await js("document.activeElement.dataset.chapter === 'find'"));
await key('Escape');
check('Esc closes it without moving the scene', await js("document.querySelector('[data-atlas-menu]').hidden && document.activeElement.classList.contains('pick-open')"));
await js("document.querySelector('.pick-open').click(); document.querySelector('[data-atlas-menu] [data-chapter=hear]').click()");
await sleep(1500);
const hear = await js("[...document.querySelectorAll('.tile')].filter((t) => t.style.visibility === 'visible').map((t) => t.dataset.chapter)");
check('one chapter: only its tiles stay, and the address says so', hear.length > 0 && hear.every((ch) => ch === 'hear') && (await js("location.search === '?chapter=hear'")), hear);
await shot('atlas-hear');
await c.go(`${base}/atlas/?chapter=hear`);
await on();
await sleep(1500);
check('a link opens on its chapter', await js("document.querySelector('[data-atlas-pick-label]').textContent === 'Hear'") && (await shown('.tile')) === hear.length);

await c.go(`${base}/atlas/`);
await on();
await sleep(1500);
await js("document.querySelector('[data-atlas-canvas]').dataset.kept = '1'");
await js("document.querySelector('.views a[href=\"/roadmap/\"]').click()");
check('the roadmap turns the same scene, with no reload', (await until("location.pathname === '/roadmap/'", 6000)) && (await js("document.querySelector('[data-atlas-canvas]').dataset.kept === '1' && document.documentElement.dataset.atlas === 'on'")));
await sleep(3500);
await shot('roadmap');
const decks = await labels('roadmap');
check('the roadmap opens on the whole road: Now at the front left, every deck back to the right, by name', decks.every((d) => d.on) && decks[0].x < 300 && decks.every((d, i) => !i || (d.x > decks[i - 1].x && d.y < decks[i - 1].y)) && (await js("document.querySelectorAll(\"[data-label='roadmap']\")[1].textContent.trim().startsWith('Sessions')")) && !(await shown("[data-label='atlas']")), decks);
await wheel(120);
await wheel(120);
await wheel(120);
const on2 = await labels('roadmap');
check('the wheel walks down the road deck by deck: the decks passed fade, the next stands at the front left', !on2[0].on && !on2[1].on && on2[2].on && on2[2].x < 720, on2);
await shot('roadmap-walk');
await js("document.querySelector('.views a[href=\"/atlas/\"]').click()");
await until("location.pathname === '/atlas/'", 6000);
await sleep(3500);
const back = await field();
check('and turns back to the Atlas', (await js("document.querySelector('[data-atlas-canvas]').dataset.kept === '1'")) && back.works.y > back.idea.y && (await shown("[data-label='atlas']")) > 10, back);

await c.go(`${base}/roadmap/#monitors`);
await on();
await sleep(3000);
const n = await js("[...document.querySelectorAll(\"[data-label='roadmap']\")].findIndex((e) => e.textContent.trim().startsWith('Monitors'))");
const at = await labels('roadmap');
check('a phase link walks to its deck', n > 0 && !at[0].on && at[n].on && at[n].x < 720 && (await js("document.querySelectorAll('#monitors li').length")) > 0, at);
await shot('roadmap-phase');

await c.go(`${base}/features/spatial-audio/`);
await js("document.querySelector('.see').setAttribute('href', '/?webgl&show=spatial-audio#hear'); document.querySelector('.see').click()");
check('see it in the scene brings its pane forward', await until("document.querySelector('.pane.presented')?.dataset.slug === 'spatial-audio' && location.hash === '#hear'", 30000));
await sleep(900);
await shot('feature-in-scene');

await c.go(`${base}/changelog/`);
await sleep(1600);
await shot('changelog');
check('the first steps have shipped, and the last waits', await js("(() => { const s = [...document.querySelectorAll('[data-ship]')]; return s[0].classList.contains('shipped') && !s.at(-1).classList.contains('shipped'); })()"));

await size(390, 844);
await c.go(`${base}/atlas/`);
await sleep(400);
await shot('atlas-phone');
const flat = () => js("!('atlas' in document.documentElement.dataset) && document.documentElement.scrollWidth <= innerWidth && document.querySelectorAll('.plain li').length > 20 && [...document.querySelectorAll('.plain li span')].every((e) => e.getClientRects().length)");
check('a phone gets a page to read, summaries and all', await flat());
await c.go(`${base}/features/spatial-audio/`);
await shot('feature-phone');
check('a feature page fits a phone', await js('document.documentElement.scrollWidth <= innerWidth'));
await size(1440, 900);
await motion('reduce');
await c.go(`${base}/roadmap/`);
check('so does reduced motion', await flat());

check('no console errors', errors.length === 0);
console.log(JSON.stringify({ ok: Object.values(checks).every(Boolean), checks, notes, errors }, null, 1));
await c.close();
process.exit(0);
