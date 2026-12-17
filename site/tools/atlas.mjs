// Drives the Atlas, the roadmap, the changelog and the feature pages in headless Chrome: the walk
// between walls, the chapter filter, what a pane says, its page, and the plain document without motion.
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
// The wall in front, whether its panes are whole on the screen and clear of each other, and how many.
const wall = () => js(`(() => {
  const w = document.querySelector('.wall.here');
  if (!w) return null;
  const boxes = [...w.querySelectorAll('.tile')].map((t) => t.getBoundingClientRect());
  const whole = boxes.every((b) => b.left >= 0 && b.right <= innerWidth && b.top >= 70 && b.bottom <= innerHeight);
  const apart = boxes.every((a, i) => boxes.every((b, j) => i >= j || a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1));
  const words = w.querySelector('.words').getBoundingClientRect();
  const orb = document.querySelector('.orb').getBoundingClientRect();
  const free = boxes.every((b) => b.right < orb.left || b.left > orb.right || b.bottom < orb.top);
  return { id: w.id, n: boxes.length, whole, apart, free, beside: boxes.every((b) => b.left >= words.right - 1) };
})()`);
const arrive = (id) => until(`(() => { const w = document.querySelector('.wall.here'); return w?.id === '${id}' && w.style.opacity === '1'; })()`, 12000);

await motion('no-preference');
for (const [page, w, h] of [['atlas', 1440, 900], ['roadmap', 1440, 900], ['atlas', 1888, 975], ['atlas', 1280, 760]]) {
  await size(w, h);
  await c.go(`${base}/${page}/`);
  const ids = await js("[...document.querySelectorAll('.wall')].map((e) => e.id)");
  const bad = [];
  for (const [i, id] of ids.entries()) {
    await js(`scrollTo({ top: ${i} * innerHeight, behavior: 'instant' })`);
    await arrive(id);
    await sleep(500);
    const at = await wall();
    if (!at || at.id !== id || !at.whole || !at.apart || !at.beside || !at.free) bad.push(at ?? id);
    if (w === 1440) await shot(`${page}-${i}-${id}`);
  }
  check(`${page} at ${w}×${h}: every wall is whole, beside its words and clear of the orb`, ids.length > 3 && !bad.length, bad);
}

await size(1440, 900);
await c.go(`${base}/atlas/`);
await js("document.querySelectorAll('[data-stop]')[2].click()");
check('a stop walks to its wall', (await arrive('planned')) && (await js("location.hash === '#planned' && document.querySelector('[data-stop][aria-current]').dataset.stop === '2'")));
const at = await js("(() => { const b = [...document.querySelectorAll('#planned .tile')].find((t) => t.textContent.includes('Curved walls')).getBoundingClientRect(); return [b.left + 40, b.top + 12]; })()");
await sleep(600);
await mouse('mouseMoved', ...at, { buttons: 0 });
await sleep(150);
check('pointing at a pane says what it is', (await js("document.querySelector('#planned [data-says]').textContent")).includes('Curved walls'));
await js("(() => { const s = document.querySelector('[data-filter]'); s.value = 'space'; s.dispatchEvent(new Event('change')); })()");
const sifted = await js("[...document.querySelectorAll('[data-stop-count]')].map((e) => Number(e.textContent))");
check('one chapter: the rest sink back and the stops count it', sifted[0] === 6 && sifted[0] + sifted[1] + sifted[2] + sifted[3] < 10 && (await js("location.search === '?chapter=space'")), sifted);
await c.go(`${base}/atlas/?chapter=hear#designed`);
check('a link opens on its wall with its chapter', (await arrive('designed')) && (await js("document.querySelector('[data-filter]').value === 'hear'")));
await js("document.querySelector('#designed .tile:not(.off)').click()");
check('a pane opens its page', await until("location.pathname === '/features/spatial-audio/' && document.querySelector('h1')?.textContent === 'Spatial audio'", 6000));
await sleep(2500);
await shot('feature');
check('the walk leaves nothing behind', await js("!('walk' in document.documentElement.dataset)"));
await js("history.back()");
check('and back to the wall', (await until("location.pathname === '/atlas/'", 6000)) && (await arrive('designed')));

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
const flat = () => js("!('walk' in document.documentElement.dataset) && document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.about')].every((e) => e.getClientRects().length)");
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
