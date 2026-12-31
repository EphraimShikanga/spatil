// Drives the live control centre in headless Chrome on WebGL2: the orb changing hands in
// Familiar's chapters, its panels and tray, notifications and music, the agent's exchanges, the
// settings pane, and the laptop chapter's video and lock.
// node tools/familiar.mjs BASE_URL [screenshot_dir]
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
const chapter = async (slug, wait = 2600) => {
  await js(`scrollTo({ top: ([...document.querySelectorAll('section.stop')].findIndex((s) => s.id === '${slug}') + 1) * innerHeight, behavior: 'instant' })`);
  await sleep(wait);
};
const click = async ([x, y]) => {
  await mouse('mouseMoved', x, y, { buttons: 0 });
  await sleep(120);
  await mouse('mousePressed', x, y);
  await mouse('mouseReleased', x, y);
  await sleep(120);
};
const centre = (sel) => js(`(() => { const b = document.querySelector('${sel}')?.getBoundingClientRect(); return b && [b.left + b.width / 2, b.top + b.height / 2]; })()`);
const press = async (sel) => click(await centre(sel));
const live = () => js('document.documentElement.dataset.familiarLive');
const canvasShown = () => js("!document.querySelector('[data-familiar-canvas]').hidden");
// Familiar is drawn, not DOM: the page keeps its orb's place in three custom properties.
const orbAt = () => js("(() => { const g = getComputedStyle(document.documentElement); return ['x', 'y', 'size'].map((k) => parseFloat(g.getPropertyValue('--familiar-' + k))); })()");
const toast = () => js("(() => { const t = document.querySelector('[data-toast]'); return t.hidden ? '' : t.textContent; })()");
const paneRect = (k) => js(`(() => { const e = document.querySelector('[data-world] > [data-key="${k}"]'); const b = e.getBoundingClientRect(); return { hidden: e.hidden, x: b.left + b.width / 2, y: b.bottom, w: b.width }; })()`);

await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}

// ── 5: the orb becomes Familiar's, and its card opens ──
await chapter('shape');
check('nothing of Familiar shows before its chapters', !(await canvasShown()));
await chapter('familiar');
await until('document.documentElement.dataset.familiarLive', 20000);
await sleep(2500);
await shot('familiar');
const orb = await orbAt();
check('the orb stands in the foot of its open card, bottom right', (await live()) === 'bottom_right' && Math.abs(orb[0] + orb[2] / 2 - 1368) < 6 && Math.abs(orb[1] + orb[2] / 2 - 836) < 6, orb);

// The Calendar destination, then Escape back, then the card closed by its own orb.
await click([1173, 458]);
await sleep(900);
await shot('familiar-calendar');
await key('Escape');
await sleep(700);
await click([1262, 458]);
await sleep(900);
await shot('familiar-windows');
await key('Escape');
await sleep(600);
// Night light's tile warms the page itself, when the next frame is drawn: without a graphics card that takes a while.
const veil = "document.querySelector('[data-night-veil]').hasAttribute('data-on')";
await click([1084, 663]);
const warm = await until(veil, 3000);
await click([1084, 663]);
check('the Night light tile warms the page, and lets go', warm && (await until(`!${veil}`, 3000)));
await click([1262, 663]);
const aether = await until("document.documentElement.dataset.scene === 'aether'", 3000);
await sleep(900);
await shot('familiar-aether');
await click([1262, 663]);
check('the scene tile switches the page to Aether and back', aether && (await until("document.documentElement.dataset.scene === 'strata'", 3000)));
await key('Escape');
await sleep(900);
await shot('familiar-closed');

const y0 = await js('scrollY');
const closed = await orbAt();
await send('Input.dispatchMouseEvent', { type: 'mouseWheel', x: closed[0] + closed[2] / 2, y: closed[1] + closed[2] / 2, deltaX: 0, deltaY: -200 });
await sleep(500);
await shot('familiar-level');
check('the wheel over the orb turns the volume, not the page', (await js('scrollY')) === y0);
await sleep(2200);
await press('[data-act="notify"]');
await sleep(1400);
await shot('familiar-banner');
await sleep(6000);
await press('[data-act="track"]');
await sleep(900);
await shot('familiar-crown');
check('a track plays on the orb', (await js("document.querySelector('[data-act=\"track\"]').getAttribute('aria-pressed')")) === 'true');
await press('[data-act="track"]');

// ── the site's menu is one tap inside it ──
await press('[data-act="open"]');
await sleep(1200);
await shot('familiar-tray');
await click([1250, 406]);
const menu = await until("!document.querySelector('nav#site-menu').hidden", 2500);
await sleep(700);
await shot('familiar-site-menu');
check("the card's tray opens the site's menu", menu);
await key('Escape');
await until("document.querySelector('nav#site-menu').hidden");

// ── a notification beside its pane, and the settings pane ──
await js(`document.querySelector('[data-slug="notifications-in-place"] [data-try]').click()`);
await until("!document.querySelector('[data-key=\"notice\"]').hidden", 4000);
await sleep(1500);
await shot('notice');
await mouse('mouseMoved', 720, 200, { buttons: 0 });
await sleep(150);
const over = await js("[...document.querySelectorAll('.notice button')].map((b) => { const r = b.getBoundingClientRect(); const t = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { w: r.width, own: t === b, top: `${t?.tagName}.${t?.className}` }; })");
const clear = over.length > 0 && over.every((o) => o.w > 30 && o.own);
check('a notification shows beside its window, with its buttons in reach', !(await paneRect('notice')).hidden && clear, over);
const [ox, oy] = await orbAt();
for (let n = 0; n < 2; n++) {
  await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: ox, y: oy }] });
  await sleep(60);
  await send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  await sleep(900);
}
check('a finger leaving the orb gives the page back', (await js("getComputedStyle(document.querySelector('[data-familiar-canvas]')).pointerEvents")) === 'none');
await js(`document.querySelector('[data-notice-close]').click()`);
await js(`document.querySelector('[data-settings-open]').click()`);
await sleep(700);
await js(`document.querySelector('[data-clock="digital"]').click(); document.querySelectorAll('[data-swatches] button')[2].click()`);
await js(`(() => { const r = document.querySelector('[data-set="scene_graph.strata.grid_spacing"]'); r.value = '0.5'; r.dispatchEvent(new Event('input')); })()`);
await sleep(900);
await shot('settings');
const line = await js("document.querySelector('[data-toml]').textContent");
check('the settings pane writes spatil.toml', line.includes('grid_spacing = 0.50') && (await js("document.documentElement.style.getPropertyValue('--accent')")) === '#8B7CF6', line);
await js(`document.querySelector('[data-settings-reset]').click(); document.querySelector('[data-settings-close]').click()`);

// ── 6: the plan waits; doing it moves the scene; undo puts it back ──
await chapter('ask', 3600);
await shot('ask');
await click([1172, 774]);
const acted = await until(`!document.querySelector('[data-key="agent-code"]').hidden`, 6000);
await sleep(2500);
await shot('ask-run');
await sleep(5200);
const code = await paneRect('agent-code');
const kitty = await paneRect('agent-kitty');
await shot('ask-done');
check('doing the plan really moves the windows', acted && code.w > 220 && kitty.w < 140, { code, kitty });
const commands = await js("document.querySelectorAll('[data-agent-log] p').length");
check('each move is a command a script could send', commands === 5, commands);

await chapter('familiar', 2200);
await chapter('ask', 3200);
const at = await orbAt();
await key('Escape');
await sleep(900);
const o = await orbAt();
const held = [o[0] + o[2] / 2, o[1] + o[2] / 2];
await mouse('mouseMoved', ...held, { buttons: 0 });
await mouse('mousePressed', ...held);
await sleep(1600);
await shot('ask-listening');
const listening = !(await paneRect('agent-kitty')).hidden;
await sleep(2400);
await mouse('mouseReleased', ...held);
await sleep(2400);
await shot('ask-heard');
check('holding the orb starts the exchange', listening, { at, o });
await js(`document.querySelector('[data-preview-for="clipboard-history"]').click()`);
await sleep(7000);
await shot('ask-clipboard');

// ── leaving: the orb goes back to being the site's ──
await chapter('hear');
check("leaving gives the orb back to the site's menu", !(await live()) && !(await canvasShown()) && (await js("document.querySelector('[data-key=\"agent-kitty\"]').hidden")));
await js("document.querySelector('button[data-orb]').click()");
check('and it opens the menu again', await until("!document.querySelector('nav#site-menu').hidden", 2000));
await key('Escape');
await sleep(400);

// ── 11: the video and the lock ──
await chapter('laptop');
await shot('laptop');
await js(`document.querySelector('[data-slug="kept-awake"] [data-try]').click()`);
await sleep(2500);
await shot('laptop-video');
const fps = Number(await js("document.querySelector('[data-fps-n]').textContent"));
const tip = await js("(() => { const b = document.querySelector('[data-kept]').getBoundingClientRect(); return [b.left, 900 - b.bottom]; })()");
check('the video is drawn, and only as often as it needs', fps > 3 && fps < 32, fps);
check('the tooltip stands beside the orb', Math.abs(tip[0] - 760) < 3 && Math.abs(tip[1] - 40) < 3, tip);
await js(`document.querySelector('[data-slug="kept-awake"] [data-try]').click()`);
await js(`document.querySelector('[data-slug="spatil-lock"] [data-try]').click()`);
await sleep(2400);
await shot('laptop-lock');
const locked = await js("({ shown: !document.querySelector('[data-lock]').hidden, inputs: document.querySelectorAll('[data-lock] input, [data-lock] [contenteditable]').length, dots: document.querySelectorAll('[data-lock-dots] i').length })");
check('the lock is a picture: dots and no field', locked.shown && locked.inputs === 0 && locked.dots > 0, locked);
check('it unlocks itself', await until("document.querySelector('[data-lock]').hidden", 6000));

await c.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await sleep(800);
await chapter('familiar', 3000);
await shot('phone-familiar');
const small = await orbAt();
await click([small[0] + small[2] / 2, small[1] + small[2] / 2]);
await sleep(1500);
await shot('phone-familiar-open');
await chapter('ask', 3000);
await shot('phone-ask');

check('no console errors', errors.length === 0);
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
await c.close();
process.exit(ok ? 0 : 1);
