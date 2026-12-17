// Drives chapters 10, 12 and 13's previews in headless Chrome on WebGL2: the window crossing two
// monitors, the share picker, direct scanout and frosted glass.
// node tools/screens.mjs BASE_URL [screenshot_dir]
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
const chapter = async (slug, wait = 2400) => {
  await js(`scrollTo({ top: ([...document.querySelectorAll('section.stop')].findIndex((s) => s.id === '${slug}') + 1) * innerHeight, behavior: 'instant' })`);
  await sleep(wait);
};
const tryIt = async (slug, wait = 1600) => {
  await js(`document.querySelector('[data-preview-for="${slug}"]').click()`);
  await sleep(wait);
};

await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}

// ── 10: how much of the window each monitor shows ──
await chapter('screens');
await shot('screens');
const shares = () =>
  js(`[...document.querySelectorAll('[data-monitor]')].map((m) => { const a = m.getBoundingClientRect(), b = m.querySelector('.crossing').getBoundingClientRect(); return Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left)) / b.width; })`);
const boxes = await js("[...document.querySelectorAll('[data-monitor]')].map((m) => { const b = m.getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map(Math.round); })");
check('the monitors stand where the world is measured from', JSON.stringify(boxes) === '[[640,130,368,230],[1032,130,368,230]]', boxes);
const half = await shares();
check('the terminal stands half on each', half.every((v) => v > 0.38 && v < 0.56), half);
const bar = () => js(`document.querySelector('[data-above="3"] rect').getBoundingClientRect().left`);
const drag = async (from, to) => {
  await mouse('mouseMoved', from, 300, { buttons: 0 });
  await mouse('mousePressed', from, 300);
  for (let k = 1; k <= 8; k++) await mouse('mouseMoved', from + ((to - from) * k) / 8, 292);
  await mouse('mouseReleased', to, 292);
  await sleep(1400);
};
const barAt = await bar();
await drag(990, 820);
const left = await shares();
check('the view from above follows', (await bar()) < barAt - 120);
await drag(840, 1200);
const right = await shares();
check('dragged across the gap, it moves from one to the other', left[0] > 0.95 && left[1] < 0.05 && right[1] > 0.95 && right[0] < 0.05, { left, right });
await js(`document.querySelector('[data-plug="1"]').click()`);
await sleep(1400);
await shot('screens-unplugged');
const alone = await js(`[...document.querySelectorAll('[data-monitor]')][0].querySelectorAll('[data-window]').length && [...[...document.querySelectorAll('[data-monitor]')][0].querySelectorAll('[data-window]')].every((w) => { const m = w.parentElement.getBoundingClientRect(), b = w.getBoundingClientRect(); return b.left > m.left - 2 && b.right < m.right + 2; })`);
check('unplugged, its windows walk over, and the last monitor has no plug to pull', alone && (await js(`document.querySelector('[data-plug="0"]').disabled`)));
await js(`document.querySelector('[data-plug="1"]').click()`);
await sleep(1200);
check('plugged in again, they go back', (await shares())[1] > 0.95);

// ── 12: the share picker ──
await chapter('others');
check('the monitors go with their chapter', (await js("getComputedStyle(document.querySelector('[data-screens]')).visibility")) === 'hidden');
await tryIt('spatil-portal');
await shot('portal');
const grouped = await js("document.querySelectorAll('.pane.grouped').length");
await js(`document.querySelector('[data-share="view"]').click()`);
check('the picker marks what would be shared', grouped === 3 && (await js("document.querySelector('[data-landing]').hasAttribute('data-share-view')")), grouped);
await js("document.querySelector('[data-share-cancel]').click()");
check('cancelling closes it', await js(`document.querySelector('[data-key="portal"]').hidden && !document.querySelector('.pane.grouped')`));

// ── 13: scanout and glass ──
await chapter('glass');
await shot('glass-before');
await tryIt('direct-scanout', 2200);
const spread = () => js(`(() => { const b = [...document.querySelectorAll('[data-world] > [data-kind="pass"]')].map((e) => e.getBoundingClientRect().left); return Math.max(...b) - Math.min(...b); })()`);
const one = await spread();
await shot('scanout');
await tryIt('direct-scanout', 2200);
const many = await spread();
check('fullscreen collapses the passes into one, and back', one < 4 && many > 40, { one, many });
await tryIt('glass', 900);
await shot('frosted');
check('glass blurs what is behind a pane', (await js(`getComputedStyle(document.querySelector('[data-world] > [data-kind="pass"]')).backdropFilter`)).includes('blur'));
await chapter('script');
check('leaving takes the glass away', !(await js("document.documentElement.hasAttribute('data-glass')")));

await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await sleep(600);
await chapter('screens');
await shot('phone-screens');

check('no console errors', errors.length === 0);
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
await c.close();
process.exit(ok ? 0 : 1);
