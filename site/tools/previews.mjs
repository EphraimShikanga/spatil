// Drives the landing's previews in headless Chrome on WebGL2: depth of field, X-ray, the tidy
// desk, the minimap, curved walls and constellations, each from its chapter card.
// node tools/previews.mjs BASE_URL [screenshot_dir]
import path from 'node:path';
import { chrome, sleep } from './cdp.mjs';

const [base, shots] = process.argv.slice(2);
const c = await chrome({ webgl: true });
const { send, js, until, mouse, errors } = c;
const shot = async (name) => {
  if (shots) await c.capture(path.join(shots, `${name}.png`));
};
const checks = {};
const notes = {};
const check = (name, ok, note) => {
  checks[name] = !!ok;
  if (note !== undefined) notes[name] = note;
};

const chapter = async (slug) => {
  await js(`scrollTo({ top: ([...document.querySelectorAll('section.stop')].findIndex((s) => s.id === '${slug}') + 1) * innerHeight, behavior: 'instant' })`);
  await sleep(1800);
};
const rect = (slug) => js(`(() => { const b = document.querySelector('[data-world] > [data-slug="${slug}"]').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, h: b.height, l: b.left, t: b.top, r: b.right, b: b.bottom }; })()`);
const chip = (slug) => js(`document.querySelector('[data-chapter-card].active [data-preview-for="${slug}"]').click()`);
const pressed = (slug) => js(`document.querySelector('[data-chapter-card].active [data-preview-for="${slug}"]').getAttribute('aria-pressed')`);
const blur = (slug) => js(`Number((document.querySelector('[data-world] > [data-slug="${slug}"]').style.filter.match(/blur\\(([\\d.]+)px\\)/) ?? [0, 0])[1])`);
const t0 = () => Date.now() / 1000;
const drag = async (from, to, steps = 8, gap = 16) => {
  const start = t0();
  const at = (k) => ({ timestamp: start + (k * gap) / 1000 });
  await mouse('mouseMoved', from[0], from[1], { buttons: 0, ...at(0) });
  await mouse('mousePressed', from[0], from[1], at(1));
  for (let k = 1; k <= steps; k++) await mouse('mouseMoved', from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps, at(k + 1));
  await mouse('mouseReleased', to[0], to[1], at(steps + 2));
};
const settle = async (slug) => {
  let last = await rect(slug);
  for (let t = 0; t < 8000; t += 250) {
    await sleep(250);
    const now = await rect(slug);
    if (Math.abs(now.x - last.x) < 0.5 && Math.abs(now.y - last.y) < 0.5 && Math.abs(now.w - last.w) < 0.5) return now;
    last = now;
  }
  return last;
};

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}

// ── depth of field ──
await chapter('space');
await chip('depth-of-field');
const hero = await rect('throw');
await mouse('mouseMoved', hero.x, hero.y, { buttons: 0 });
await sleep(1500);
const [heroBlur, farBlur] = [await blur('throw'), await blur('depth-of-field')];
await shot('dof');
check('depth of field softens the far panes and keeps the hovered one sharp', heroBlur < 0.2 && farBlur > 1, { heroBlur, farBlur });
await chapter('focus');
check('leaving the chapter ends a preview', (await blur('depth-of-field')) === 0 && (await js(`document.querySelector('[data-world] > [data-slug="throw"]').style.filter`)) === '');

// ── X-ray ──
const clear = () => js(`document.querySelectorAll('[data-world] > .pane.xray').length`);
await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: 'x', code: 'KeyX', windowsVirtualKeyCode: 88 });
await sleep(500);
const held = await clear();
await shot('xray');
await send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'x', code: 'KeyX', windowsVirtualKeyCode: 88 });
await sleep(400);
check('holding X clears the front panes, and letting go fills them', held > 0 && (await clear()) === 0, held);

// ── the tidy desk ──
const [kept, left] = [await rect('dialogs-and-popups'), await rect('window-states')];
await chip('tidy-desk');
await drag([kept.x, kept.y], [kept.x + 12, kept.y], 3, 16);
await sleep(7000);
const [kept2, left2] = [await settle('dialogs-and-popups'), await settle('window-states')];
await shot('tidy');
check('the tidy desk sends back what you left alone and keeps what you touched', left2.w < left.w * 0.9 && kept2.w > kept.w * 0.95, { kept: [kept.w, kept2.w], left: [left.w, left2.w] });
await chip('tidy-desk');
const back = await settle('window-states');
check('ending the tidy desk brings the panes home', Math.abs(back.w - left.w) < 2, { back: back.w, was: left.w });

// ── the minimap ──
await chapter('find');
await sleep(800);
const ink = await js(`(() => { const c = document.querySelector('[data-minimap]'); const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] + d[i + 1] + d[i + 2] > 120) n++; return n; })()`);
check('the minimap draws the track and the frame strip', ink > 200, ink);

// ── curved walls ──
await chapter('shape');
const flat = await settle('aether');
await chip('curved-walls');
await sleep(1200);
const bent = await settle('aether');
await shot('bend');
await chip('curved-walls');
await sleep(1200);
const unbent = await settle('aether');
check('bend turns the panes into an arc, and back', (await pressed('curved-walls')) === 'false' && Math.abs(bent.w - flat.w) + Math.abs(bent.x - flat.x) > 8 && Math.abs(unbent.x - flat.x) < 2 && Math.abs(unbent.w - flat.w) < 2, { flat, bent, unbent });

// ── constellations ──
await chip('constellations');
const lasso = await js(`getComputedStyle(document.querySelector('.lasso')).display !== 'none'`);
const [a, b] = [await rect('aether'), await rect('constellations')];
const box = [Math.min(a.l, b.l) - 30, Math.min(a.t, b.t) - 30, Math.max(a.r, b.r) + 30, Math.max(a.b, b.b) + 30];
const ring = [[box[0], box[1]], [box[2], box[1]], [box[2], box[3]], [box[0], box[3]], [box[0], box[1] + 4]];
const startLasso = t0();
await mouse('mouseMoved', ring[0][0], ring[0][1], { buttons: 0, timestamp: startLasso });
await mouse('mousePressed', ring[0][0], ring[0][1], { timestamp: startLasso });
for (let k = 1; k < ring.length; k++) await mouse('mouseMoved', ring[k][0], ring[k][1], { timestamp: startLasso + k * 0.02 });
await mouse('mouseReleased', ring[0][0], ring[0][1], { timestamp: startLasso + 0.2 });
await sleep(400);
const grouped = await js(`document.querySelectorAll('[data-world] > .pane.grouped').length`);
await shot('lasso');
const before = await rect('constellations');
const lead = await rect('aether');
await drag([lead.x, lead.y + 20], [lead.x - 160, lead.y + 20], 8, 16);
const after = await settle('constellations');
check('a lasso joins panes, and dragging one moves the rest', lasso && grouped >= 2 && Math.abs(after.x - before.x) > 40, { lasso, grouped, before: before.x, after: after.x });
await c.key('Escape');
await sleep(300);
check('Esc lets the group go', (await js(`document.querySelectorAll('[data-world] > .pane.grouped').length`)) === 0 && !(await js("document.querySelector('[data-landing]').hasAttribute('data-overview')")));

check('no console errors', errors.length === 0);
await c.close();
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
process.exit(ok ? 0 : 1);
