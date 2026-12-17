// Drives the live landing in headless Chrome on WebGL2: the handover, every chapter, the touches,
// the console and config, the glass, the overview, reduced motion, and console errors.
// node tools/shot.mjs BASE_URL [screenshot_dir]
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
  if (note !== undefined) notes[name] = note;
};

const rectOf = (sel) => js(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return null; const b = e.getBoundingClientRect(); return [b.left, b.top, b.width, b.height]; })()`);
const visiblePanes = (filter) =>
  js(`[...document.querySelectorAll('[data-world] > .pane')].map((e, i) => ({ i, e })).filter(({ e }) => e.style.visibility !== 'hidden' && !e.hidden && (${filter})(e)).map(({ i, e }) => { const b = e.getBoundingClientRect(); return { i, x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, h: b.height }; })`);
const hittable = (filter) =>
  `(e) => (${filter})(e) && (() => { const b = e.getBoundingClientRect(); return document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2)?.closest('[data-world] > .pane') === e; })()`;
const paneRect = (i) => js(`(() => { const b = document.querySelectorAll('[data-world] > .pane')[${i}].getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, h: b.height }; })()`);
const settled = async (i, ms = 6000) => {
  let last = await paneRect(i);
  for (let t = 0; t < ms; t += 250) {
    await sleep(250);
    const now = await paneRect(i);
    if (Math.abs(now.x - last.x) < 0.5 && Math.abs(now.y - last.y) < 0.5 && Math.abs(now.w - last.w) < 0.5) return now;
    last = now;
  }
  return null;
};
const chapter = async (n) => {
  await js(`scrollTo({ top: ${n ? n + 1 : 0} * innerHeight, behavior: 'instant' })`);
  await sleep(1800);
};
// Events carry their own timestamps, `gap` ms apart: headless Chrome delivers them too unevenly for a flick to read as one.
const drag = async (from, to, steps, gap) => {
  const t0 = Date.now() / 1000;
  const at = (k) => ({ timestamp: t0 + (k * gap) / 1000 });
  await mouse('mouseMoved', from[0], from[1], { buttons: 0, ...at(0) });
  await mouse('mousePressed', from[0], from[1], at(1));
  for (let k = 1; k <= steps; k++) {
    await mouse('mouseMoved', from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps, at(k + 1));
  }
  await mouse('mouseReleased', to[0], to[1], at(steps + 2));
};
const click = async (x, y) => {
  await mouse('mouseMoved', x, y, { buttons: 0 });
  await mouse('mousePressed', x, y);
  await mouse('mouseReleased', x, y);
};
const near = (a, b, px) => a && b && a.every((v, k) => Math.abs(v - b[k]) <= px);

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });

// ── the handover ──
await c.go(`${base}/?webgl`);
const started = await until("document.documentElement.dataset.live === 'on'", 30000);
check('the live scene starts', started, await js('document.documentElement.dataset.live'));
if (!started) {
  console.log(JSON.stringify({ ok: false, checks, notes, errors }, null, 1));
  await c.close();
  process.exit(1);
}
await sleep(800);
const flatShot = await rectOf('[data-shot]');
const worldShot = await rectOf('[data-world] > [data-kind="shot"]');
check('the poster hands over without a jump', near(flatShot, worldShot, 2), { flatShot, worldShot });
await shot('poster');

// ── every chapter ──
const slugs = await js("[...document.querySelectorAll('section.stop')].map((s) => s.id)");
const missed = [];
for (let n = 1; n < slugs.length; n++) {
  await js(`scrollTo({ top: ${n + 1} * innerHeight, behavior: 'instant' })`);
  await sleep(400);
  const [hash, count] = await js("[location.hash, document.querySelector('[data-count]').textContent]");
  if (hash !== `#${slugs[n]}` || !count.startsWith(String(n).padStart(2, '0'))) missed.push({ n, hash, count });
}
check('scrolling reaches every chapter and sets the fragment', slugs.length > 10 && missed.length === 0, missed);

// A part-way scroll never rests between stops: short of halfway it settles back, past it it plays on.
const wheel = async (screens) => {
  await js(`scrollTo({ top: 4 * innerHeight, behavior: 'instant' })`);
  await sleep(600);
  await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: 900, y: 450, deltaX: 0, deltaY: Math.round(900 * screens) });
  await sleep(1500);
  return js('scrollY / innerHeight');
};
const back = await wheel(0.3);
const on = await wheel(0.7);
check('a part-way scroll settles on a stop', Math.abs(back - 4) < 0.01 && Math.abs(on - 5) < 0.01, { back, on });

// ── throw and flick ──
await chapter(1);
await shot('space');
const throwable = (await visiblePanes(hittable("(e) => e.dataset.kind === 'feature' && e.dataset.chapter === '1'"))).sort((a, b) => a.x - b.x);
if (throwable.length >= 2) {
  const p = throwable[0];
  await drag([p.x, p.y], [p.x + 220, p.y - 20], 8, 16);
  const after = await settled(p.i);
  check('a throw moves a pane and it settles', after && Math.abs(after.x - p.x) > 60, { before: p, after });

  // The rightmost pane: sunk back, it stays in sight to be clicked.
  const q = throwable.at(-1);
  await drag([q.x, q.y], [q.x, q.y + 200], 5, 12);
  await sleep(1500);
  const down = await settled(q.i);
  check('a flick down minimizes: it sinks back', down && down.w < q.w * 0.6, { before: q, after: down });
  // Sunk back, it may sit partly behind its neighbours: click a part of it that shows.
  const spot = await js(`(() => { const e = document.querySelectorAll('[data-world] > .pane')[${q.i}]; const b = e.getBoundingClientRect();
    for (let fy = 0.5; fy > 0; fy -= 0.1) for (const fx of [0.5, 0.3, 0.7, 0.15, 0.85]) {
      const x = b.left + b.width * fx, y = b.top + b.height * fy;
      if (document.elementFromPoint(x, y)?.closest('[data-world] > .pane') === e) return [x, y];
    } return null; })()`);
  if (down && spot) {
    await click(spot[0], spot[1]);
    const back = await settled(q.i);
    check('a click restores a minimized pane', back && Math.abs(back.w - q.w) < q.w * 0.15, { back });
  } else check('a click restores a minimized pane', false, { down, spot });
  await drag([q.x, q.y], [q.x, q.y + 200], 5, 12);
  await sleep(800);
  await chapter(2);
  await chapter(1);
  const home = await settled(q.i);
  check('leaving the chapter brings a minimized pane home', home && Math.abs(home.w - q.w) < q.w * 0.15, { home });
} else check('a throw moves a pane and it settles', false, 'no visible panes in chapter 1');

// ── present ──
await chapter(2);
const works = await visiblePanes(hittable("(e) => e.dataset.kind === 'feature' && e.dataset.chapter === '2' && e.classList.contains('s-works')"));
if (works.length) {
  await click(works[0].x, works[0].y);
  const dims = await until("document.querySelector('[data-landing]').hasAttribute('data-presenting') && !document.querySelector('[data-dimmer]').hidden");
  await sleep(900);
  await shot('present');
  await key('Escape');
  const restores = await until("!document.querySelector('[data-landing]').hasAttribute('data-presenting')");
  await sleep(900);
  check('present dims the world and Esc restores it', dims && restores && (await js("document.querySelector('[data-dimmer]').hidden")));
} else check('present dims the world and Esc restores it', false, 'no working pane in chapter 2');

// ── Alt+Tab framing ──
await chapter(3);
const biggest = async () => Math.max(...(await visiblePanes("(e) => e.dataset.kind === 'feature' && e.dataset.chapter === '3'")).map((p) => p.w));
const before = await biggest();
await key('ArrowRight');
await sleep(1500);
const framedOne = await biggest();
await shot('find-framed');
await key('ArrowRight');
await sleep(1500);
const framedTwo = await biggest();
await key('Escape');
await sleep(1200);
check('the arrows frame panes', framedOne > before * 1.3 && framedTwo > before * 1.3, { before, framedOne, framedTwo });
check('Esc unframes before it opens the overview', !(await js("document.querySelector('[data-landing]').hasAttribute('data-overview')")));

// ── Aether ──
await chapter(4);
await js("document.querySelector('[data-chapter-card].active [data-scene-set=\"aether\"]').click()");
const aether = await until("document.querySelector('[data-landing]').hasAttribute('data-aether')", 5000);
await sleep(600);
await shot('aether');
await js("document.querySelector('[data-chapter-card].active [data-scene-set=\"strata\"]').click()");
const strata = await until("!document.querySelector('[data-landing]').hasAttribute('data-aether')", 5000);
check('Aether switches, and back', aether && strata && (await js("localStorage.getItem('spatil.scene')")) === 'strata');

// ── the glass ──
const glass = slugs.indexOf('glass');
await chapter(glass);
const pass = (k) => `document.querySelector('[data-chapter-card].active [data-pass="${k}"]')`;
const featuresShown = () => js(`[...document.querySelectorAll('[data-world] > .pane[data-kind="feature"]')].filter((e) => !e.hidden).length`);
const shown = await featuresShown();
await js(`${pass('windows')}.click()`);
await sleep(500);
const hiddenAll = (await featuresShown()) === 0;
await js(`${pass('shadows')}.click()`);
await js(`${pass('night')}.click()`);
await sleep(600);
await shot('glass');
const night = (await js('document.documentElement.style.filter')).includes('night-light');
await js(`${pass('windows')}.click(); ${pass('shadows')}.click(); ${pass('night')}.click()`);
await sleep(400);
check('the glass toggles', shown > 0 && hiddenAll && night && (await featuresShown()) === shown && !(await js('document.documentElement.style.filter')), { shown, hiddenAll, night });

// ── the console ──
const script = slugs.indexOf('script');
await chapter(script);
const firstReply = await js("document.querySelector('[data-log]').textContent");
check('the console reports the scene on arrival', firstReply.includes('scene_state'));
const scriptPanes = await visiblePanes(`(e) => e.dataset.chapter === '${script}'`);
const say = async (line) => {
  await js(`(() => { const f = document.querySelector('[data-console]'); f.elements.namedItem('line').value = ${JSON.stringify(line)}; f.requestSubmit(); })()`);
  await sleep(1600);
  return js("document.querySelector('[data-log]').lastElementChild.textContent");
};
const moved = await say('{"command": "move", "window_id": 2, "args": [0.4, 0, 0.3]}');
const scriptAfter = await visiblePanes(`(e) => e.dataset.chapter === '${script}'`);
const shifted = scriptPanes.some((p) => {
  const q = scriptAfter.find((r) => r.i === p.i);
  return !q || Math.hypot(q.x - p.x, q.y - p.y) > 20 || Math.abs(q.w - p.w) > 10;
});
check('the console moves a pane', !moved.includes('error') && shifted, { reply: moved });
const wrong = await say('{"command": "fly"}');
check('the console answers a wrong command with an error', wrong.includes('error'), wrong);
await say('{"command": "reset_view"}');

// ── the config ──
const edit = async (text) => {
  await js(`(() => { const t = document.querySelector('[data-config]'); t.value = ${JSON.stringify(text)}; t.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(700);
};
const toml = await js("document.querySelector('[data-config]').value");
await edit(toml.replace('mode = "strata"', 'mode = "aether"'));
const configAether = await until("document.querySelector('[data-landing]').hasAttribute('data-aether')", 4000);
await shot('script-aether');
await edit(toml.replace('window_pitch = 45.0', 'window_pitch = "steep"'));
const shows = await js("document.querySelector('[data-config-state]').hasAttribute('data-error')");
await edit(toml);
const clean = await until("!document.querySelector('[data-landing]').hasAttribute('data-aether') && !document.querySelector('[data-config-state]').hasAttribute('data-error')", 4000);
check('a config edit changes the scene', configAether && clean);
check('a config error is shown', shows);

// ── the overview ──
await chapter(1);
await key('Escape');
const overview = await until("document.querySelector('[data-landing]').hasAttribute('data-overview')");
await sleep(2500);
await shot('overview');
const labels = await visiblePanes("(e) => e.dataset.kind === 'label'");
check('Esc opens the overview with every chapter named', overview && labels.length === slugs.length, labels.length);
const named = await visiblePanes(hittable("(e) => e.dataset.kind === 'label' && !e.querySelector('a[href=\"#flat\"]')"));
const target = named.find((l) => l.y > 120 && l.y < 860) ?? named[0];
const targetSlug = await js(`document.querySelectorAll('[data-world] > .pane')[${target.i}].querySelector('a').getAttribute('href')`);
await click(target.x, target.y);
await sleep(1200);
check('a name on the overview takes you to its chapter', !(await js("document.querySelector('[data-landing]').hasAttribute('data-overview')")) && (await js('location.hash')) === targetSlug, { targetSlug });

check('no console errors', errors.length === 0);
const liveErrors = errors.splice(0);

// ── reduced motion ──
await c.close();
const r = await chrome({ webgl: true });
await r.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'reduce' }] });
await r.go(`${base}/?webgl`);
await sleep(1500);
const off = (await r.js('document.documentElement.dataset.live')) === 'off';
await r.js("document.getElementById('space').scrollIntoView({ behavior: 'instant' })");
const poster = await r.until("(() => { const i = document.querySelector('#space .poster-img'); return i && i.complete && i.naturalWidth > 0 && i.getBoundingClientRect().height > 100; })()", 6000);
if (shots) await r.capture(path.join(shots, 'reduced.png'));
const offerShown = await r.js("getComputedStyle(document.querySelector('[data-live-on]')).display !== 'none'");
check('reduced motion shows the posters', off && poster && offerShown, { off, poster, offerShown });
check('no console errors with reduced motion', r.errors.length === 0);
const reducedErrors = r.errors.splice(0);
await r.close();

const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: [...liveErrors, ...reducedErrors].slice(0, 10) }, null, 1));
process.exit(ok ? 0 : 1);
