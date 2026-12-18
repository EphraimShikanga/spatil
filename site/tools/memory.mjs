// Drives the page's memory features in headless Chrome on WebGL2: world undo, the
// timeline, places and session restore, the frame counter, idle, replay, bug bundles and the
// scene inspector.
// node tools/memory.mjs BASE_URL [screenshot_dir]
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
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
const rect = (slug) => js(`(() => { const b = document.querySelector('[data-world] > [data-slug="${slug}"]').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, h: b.height, t: b.top }; })()`);
const chip = (slug) => js(`document.querySelector('[data-chapter-card].active [data-preview-for="${slug}"]').click()`);
const paneButton = (slug, sel = '[data-try]') => js(`document.querySelector('[data-world] > [data-slug="${slug}"] ${sel}').click()`);
const toast = () => js(`(() => { const t = document.querySelector('[data-toast]'); return t.hidden ? '' : t.textContent; })()`);
const live = () => until("document.documentElement.dataset.live === 'on'", 30000);
const t0 = () => Date.now() / 1000;
const drag = async (from, to, steps = 6, gap = 16) => {
  const start = t0();
  const at = (k) => ({ timestamp: start + (k * gap) / 1000 });
  await mouse('mouseMoved', from[0], from[1], { buttons: 0, ...at(0) });
  await mouse('mousePressed', from[0], from[1], at(1));
  for (let k = 1; k <= steps; k++) await mouse('mouseMoved', from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps, at(k + 1));
  // Held still before letting go, so it lands where it was dropped.
  await mouse('mouseReleased', to[0], to[1], { timestamp: start + (steps + 1) * gap / 1000 + 0.3 });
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
const near = (a, b, px = 3) => Math.abs(a.x - b.x) < px && Math.abs(a.y - b.y) < px;
const PANE = 'session-restore';
const moveIt = async () => {
  const r = await rect(PANE);
  await drag([r.x, r.t + 10], [r.x + 180, r.t + 10]);
  return settle(PANE);
};

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await live())) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}
await js("localStorage.removeItem('spatil.session'); localStorage.removeItem('spatil.place')");

// ── world undo ──
await chapter('time');
const home = await settle(PANE);
const moved = await moveIt();
await c.key('z', 'KeyZ', { modifiers: 2 });
const undone = await settle(PANE);
check('Ctrl+Z puts a dragged pane back', !near(moved, home, 40) && near(undone, home), { home, moved, undone, toast: await toast() });
await c.key('z', 'KeyZ', { modifiers: 2 });
await sleep(200);
check('Ctrl+Z with nothing left to undo says so', (await toast()).startsWith('Nothing to undo'));

// ── the timeline ──
const again = await moveIt();
await sleep(400);
const scrub = (what) => js(`(() => { const r = document.querySelector('[data-scrub]'); ${what} })()`);
await scrub(`r.dispatchEvent(new PointerEvent('pointerdown')); r.value = '0'; r.dispatchEvent(new Event('input'));`);
const past = await settle(PANE);
const ruler = await js(`(() => { const r = document.querySelector('[data-timeline]'); return { shown: getComputedStyle(r).opacity, at: r.style.getPropertyValue('--at'), head: r.querySelector('[data-at]').textContent, marks: [...r.querySelectorAll('[data-mark]')].map((m) => m.textContent) }; })()`);
check('the timeline is a ruler of clock times, its playhead where you scrub', ruler.shown === '1' && Number(ruler.at) === 0 && /^\d\d:\d\d/.test(ruler.head) && ruler.marks.at(-1) === 'now' && /^\d\d:\d\d/.test(ruler.marks[0]), ruler);
await shot('timeline');
await scrub(`r.dispatchEvent(new PointerEvent('pointerup'));`);
const present = await settle(PANE);
check('scrubbing shows the world as it was, and letting go returns to now', near(past, home) && near(present, again), { past, present, again });
await chip('timeline');
await sleep(1500);
const rewound = await rect(PANE);
await sleep(4500);
const after = await settle(PANE);
check('Rewind sweeps back through the visit and returns', Math.abs(rewound.x - again.x) > 20 && near(after, again), { rewound: rewound.x, after: after.x, now: again.x });

// ── places, and session restore across reloads ──
await chip('places');
await sleep(300);
const saved = await js("localStorage.getItem('spatil.place')");
await until("localStorage.getItem('spatil.session') !== null", 3000);
const session = await js("localStorage.getItem('spatil.session')");
check('Save this place stores the arrangement', !!saved && saved.includes(':'), saved);
await c.go(`${base}/?webgl&reload#time`);
await live();
const welcome = await toast();
await sleep(2500);
const restored = await settle(PANE);
check('a reload keeps the arrangement', near(restored, again, 6) && welcome.includes('where you left them'), { restored, again, session, welcome });
await paneButton(PANE);
const forgotten = await settle(PANE);
check('Forget my arrangement puts everything back and clears it', near(forgotten, home, 6) && (await js("localStorage.getItem('spatil.session')")) === null, forgotten);
await c.go(`${base}/?webgl&place=${encodeURIComponent(saved)}#time`);
await live();
const greeting = await toast();
await sleep(2500);
const linked = await settle(PANE);
check('a ?place= link opens the saved place', near(linked, again, 6) && greeting.includes('someone saved'), { linked, again, greeting });
await c.go(`${base}/?webgl&place=nonsense.0:1,2,3,4#time`);
await live();
await sleep(600);
check('a link from another version of the page is refused', (await toast()).includes('another version'));
await js("localStorage.removeItem('spatil.session'); localStorage.removeItem('spatil.place')");
await c.go(`${base}/?webgl`);
await live();

// ── render on demand ──
const fps = () => js(`(() => { const f = document.querySelector('[data-fps]'); return f.hidden ? null : Number(f.querySelector('[data-fps-n]').textContent); })()`);
const zero = async () => {
  for (let t = 0; t < 8000; t += 200) {
    if ((await fps()) === 0) return 0;
    await sleep(200);
  }
  return fps();
};
await chapter('laptop');
const still = await zero();
const p = await rect('render-on-demand');
await drag([p.x, p.t + 10], [p.x + 80, p.t + 10], 10, 30);
const busy = await fps();
const calm = await zero();
check('the frame counter reads 0 when still and counts while something moves', still === 0 && busy > 0 && calm === 0, { still, busy, calm });
await chapter('time');
check('the frame counter shows only in its chapter', await js(`document.querySelector('[data-fps]').hidden`));

// ── idle ──
await chapter('laptop');
await paneButton('idle');
await sleep(800);
const dimmed = await js(`document.documentElement.hasAttribute('data-idle') && !document.querySelector('[data-idle-pill]').hidden`);
await sleep(6500);
const flown = await js(`(() => { const c = document.querySelector('[data-fake-cursor]'); const h = document.querySelector('button[data-orb] [data-hand="second"]'); return { cursor: !c.hidden, hand: Number(h.getAttribute('opacity')), hidden: document.documentElement.hasAttribute('data-idle-cursor') }; })()`);
await shot('idle');
await mouse('mouseMoved', 700, 400, { buttons: 0 });
await sleep(2500);
const woke = await js(`(() => ({ idle: document.documentElement.hasAttribute('data-idle'), cursor: !document.querySelector('[data-fake-cursor]').hidden, hand: Number(document.querySelector('button[data-orb] [data-hand="second"]').getAttribute('opacity')) }))()`);
check('idle dims the world with "Move to stay"', dimmed);
check('idle longer, and the cursor becomes the orb\'s second hand', flown.hand > 0.6 && flown.hidden, flown);
check('moving brings everything back', !woke.idle && !woke.cursor && woke.hand === 0, woke);

// ── input replay ──
await chapter('open');
const r = await rect('scene-inspector');
await drag([r.x, r.t + 10], [r.x + 120, r.t + 10]);
await settle('scene-inspector');
await chip('input-replay');
await sleep(500);
const replaying = await js(`document.documentElement.hasAttribute('data-replaying') && !document.querySelector('[data-replay-pill]').hidden && getComputedStyle(document.querySelector('[data-chapter-card].active')).visibility === 'hidden'`);
await shot('replay');
await c.key('Escape');
await sleep(300);
check('Replay plays the last 30 seconds, hides the cards, and Esc stops it', replaying && !(await js(`document.documentElement.hasAttribute('data-replaying')`)), replaying);

// ── bug bundles ──
const downloads = mkdtempSync(path.join(tmpdir(), 'site-bundle-'));
await send('Browser.setDownloadBehavior', { behavior: 'allow', downloadPath: downloads });
await c.key('b', 'KeyB');
let files = [];
for (let t = 0; t < 6000 && files.filter((f) => !f.endsWith('.crdownload')).length < 2; t += 200) {
  await sleep(200);
  files = readdirSync(downloads);
}
const png = files.find((f) => f.endsWith('.png'));
const json = files.find((f) => f.endsWith('.json'));
let report = {};
try {
  report = JSON.parse(readFileSync(path.join(downloads, json), 'utf8'));
} catch {}
const keys = ['scene', 'build', 'backend', 'adapter', 'page'].filter((k) => k in report);
check('B saves a bug bundle: a picture and the scene', png && statSync(path.join(downloads, png)).size > 10_000 && keys.length === 5 && report.scene?.panes?.length > 50, { files, keys });
rmSync(downloads, { recursive: true, force: true });

// ── the scene inspector ──
await chip('scene-inspector');
await sleep(200);
const target = await settle('crates');
await mouse('mouseMoved', target.x, target.t + 10, { buttons: 0 });
await mouse('mousePressed', target.x, target.t + 10);
await mouse('mouseMoved', target.x + 90, target.t + 10);
await mouse('mouseReleased', target.x + 90, target.t + 10);
await sleep(600);
const shown = await js(`(() => { try { return JSON.parse(document.querySelector('[data-inspector-out]').textContent); } catch { return null; } })()`);
const stayed = await settle('crates');
await shot('inspector');
check('the inspector shows the clicked pane, and the click does not move it', shown?.title && shown.home?.length === 3 && near(stayed, target), { shown: shown?.title, target, stayed });
await c.key('Escape');
await sleep(200);
check('Esc closes the inspector', await js(`document.querySelector('[data-inspector]').hidden && !document.documentElement.hasAttribute('data-inspecting')`));

check('no console errors', errors.length === 0);
await c.close();
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
process.exit(ok ? 0 : 1);
