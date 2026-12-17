// Drives the worlds and touches in headless Chrome on WebGL2: chapter
// 7's spatial audio, chapter 8's Tidewater, chapter 14's console with `spatil msg`, the presented
// pane in Focus, Shape's card that follows the scene, and Get's links.
// node tools/worlds.mjs BASE_URL [screenshot_dir]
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

const chapter = async (slug, wait = 2000) => {
  await js(`scrollTo({ top: ([...document.querySelectorAll('section.stop')].findIndex((s) => s.id === '${slug}') + 1) * innerHeight, behavior: 'instant' })`);
  await sleep(wait);
};
const rectOf = (sel) => js(`(() => { const b = document.querySelector('[data-world] > ${sel}').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, t: b.top, l: b.left }; })()`);
const centreOf = (sel) => js(`(() => { const b = document.querySelector('${sel}').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
const t0 = () => Date.now() / 1000;
// A real click: a scripted one is no user gesture, so audio would stay suspended.
const click = async ([x, y]) => {
  const start = t0();
  await mouse('mouseMoved', x, y, { buttons: 0, timestamp: start });
  await mouse('mousePressed', x, y, { timestamp: start + 0.01 });
  await mouse('mouseReleased', x, y, { timestamp: start + 0.06 });
};
const drag = async (from, to, steps = 8, gap = 16) => {
  const start = t0();
  const at = (k) => ({ timestamp: start + (k * gap) / 1000 });
  await mouse('mouseMoved', from[0], from[1], { buttons: 0, ...at(0) });
  await mouse('mousePressed', from[0], from[1], at(1));
  for (let k = 1; k <= steps; k++) await mouse('mouseMoved', from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps, at(k + 1));
  await mouse('mouseReleased', to[0], to[1], { timestamp: start + ((steps + 1) * gap) / 1000 + 0.3 });
};
const voice = (key) => js(`(() => { const d = document.querySelector('[data-world] > [data-key="${key}"]').dataset; return { gain: Number(d.gain), pan: Number(d.pan) }; })()`);
const playPressed = () => js(`document.querySelector('[data-chapter-card].active [data-play]')?.getAttribute('aria-pressed')`);
const mix = () => js(`Number(getComputedStyle(document.querySelector('[data-landing]')).getPropertyValue('--world-mix') || 0)`);
const say = async (line) => {
  await js(`(() => { const f = document.querySelector('[data-console]'); f.elements.namedItem('line').value = ${JSON.stringify(line)}; f.requestSubmit(); })()`);
  await sleep(1600);
  return js(`[...document.querySelector('[data-log]').children].slice(-2).map((p) => p.className + ' ' + p.textContent)`);
};

await send('Emulation.setDeviceMetricsOverride', { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}

// ── 2 Focus: a presented pane, as its frame draws it ──
await chapter('focus');
await click(await centreOf('[data-world] > [data-slug="window-states"]'));
await sleep(2500);
const presented = await js(`(() => { const el = document.querySelector('[data-world] > [data-slug="window-states"]'); const b = el.getBoundingClientRect(); return { on: el.classList.contains('presented'), view: getComputedStyle(el.querySelector('.present-view')).display, left: Math.round(b.left), width: Math.round(b.width) }; })()`);
check("a presented pane shows its four states, right of the card at the frame's 600 px", presented.on && presented.view === 'block' && presented.left > 640 && Math.abs(presented.width - 600) < 40, presented);
await shot('focus-presented');
await c.key('Escape', 'Escape');
await sleep(1500);
check('Esc puts it back', !(await js(`document.querySelector('[data-world] > [data-slug="window-states"]').classList.contains('presented')`)));

// ── 4 Shape: the front pane is the scene you are in ──
await chapter('shape');
const title = () => js(`(() => { const el = document.querySelector('[data-world] > [data-slug="aether"]'); return [...el.querySelectorAll('.head')].find((h) => h.checkVisibility())?.textContent.trim(); })()`);
const inStrata = await title();
await js(`document.querySelector('[data-chapter-card].active [data-scene-set="aether"]').click()`);
await sleep(800);
const inAether = await title();
await js(`document.querySelector('[data-chapter-card].active [data-scene-set="strata"]').click()`);
await sleep(800);
check("Shape's front pane is Strata's card in Strata and Aether's in Aether", inStrata === 'Strata' && inAether === 'Aether', { inStrata, inAether });

// ── 7 Hear ──
await chapter('hear');
const [a0, b0] = [await voice('loop-a'), await voice('loop-b')];
check('B, further back and right, is quieter and further right than A', b0.pan > a0.pan && b0.pan > 0 && b0.gain < a0.gain, { a0, b0 });
check('each loop pane has its rings', await js(`document.querySelectorAll('[data-world] > [data-key^="loop-"] .rings').length === 2`));
await click(await centreOf('[data-chapter-card].active [data-play]'));
await sleep(600);
const playing = (await playPressed()) === 'true';
await shot('hear');
const loopA = await rectOf('[data-key="loop-a"]');
await drag([loopA.x, loopA.t + 12], [loopA.x + 420, loopA.t + 12]);
await sleep(1500);
const a1 = await voice('loop-a');
check("the card's Play starts the loops, and dragging a pane moves its sound", playing && a1.pan > a0.pan + 0.1, { playing, before: a0, after: a1 });
await chapter('worlds', 600);
check('leaving the chapter stops the sound', (await js(`document.querySelector('[data-chapter-card="7"] [data-play]').getAttribute('aria-pressed')`)) === 'false');
await js(`localStorage.setItem('spatil.sound', 'off'); document.documentElement.dataset.sound = 'off'`);
await chapter('hear');
await click(await centreOf('[data-chapter-card].active [data-play]'));
await sleep(300);
check('with Sound off in the menu, Play says so and plays nothing', (await js(`document.querySelector('[data-toast]').textContent`)).startsWith('Sound is off') && (await playPressed()) === 'false');
await js(`localStorage.removeItem('spatil.sound'); document.documentElement.dataset.sound = 'on'`);
check('the menu has a Sound switch', await js(`!!document.querySelector('[data-pref="sound"]')`));

// ── 8 Worlds: Tidewater, and only Tidewater ──
await chapter('worlds');
const faded = await until(`Number(getComputedStyle(document.querySelector('[data-landing]')).getPropertyValue('--world-mix') || 0) > 0.95`, 15000);
await sleep(800);
// The sky's own pixels, by the hour: a spot of it away from the sun, through a screenshot.
const setHour = async (h) => {
  await js(`(() => { const i = document.querySelector('[data-hour]'); i.value = ${h}; i.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await sleep(1800);
};
const sky = async () => {
  const { data } = await send('Page.captureScreenshot', { format: 'png' });
  return js(`(async () => { const i = new Image(); i.src = 'data:image/png;base64,${data}'; await i.decode(); const c = document.createElement('canvas'); c.width = c.height = 1; const g = c.getContext('2d'); g.drawImage(i, 640, 150, 1, 1, 0, 0, 1, 1); return [...g.getImageData(0, 0, 1, 1).data].slice(0, 3).reduce((a, b) => a + b); })()`);
};
await setHour(12);
const noon = await sky();
await shot('worlds-noon');
await setHour(23);
const night = await sky();
await shot('worlds-night');
const told = await js("[document.querySelector('[data-hour-out]').textContent, document.querySelector('[data-hour-follow]').getAttribute('aria-pressed')]");
check('the slider turns the sky from noon to night', noon > night + 150 && told[0] === '23:00' && told[1] === 'false', { noon, night, told });
await js("document.querySelector('[data-hour-follow]').click()");
const clock = await js("[document.querySelector('[data-hour-out]').textContent.slice(0, 2), String(new Date().getHours()).padStart(2, '0')]");
check('Follow the clock takes it back to now', clock[0] === clock[1], clock);
const reflections = await js(`[...document.querySelectorAll('.reflections > *')].filter((e) => e.style.visibility === 'visible' && Number(e.style.opacity) > 0.2).length`);
const windows = await js(`['tw-code', 'tw-kitty', 'tw-tide', 'tw-music'].filter((k) => document.querySelector('[data-world] > [data-key="' + k + '"]')?.style.visibility === 'visible').length`);
check('Tidewater fades in over the grid in chapter 8', faded && (await js(`document.querySelector('[data-landing]').hasAttribute('data-tidewater')`)), { mix: await mix() });
check("its windows stand where the frame shows them, each reflected in the water", windows >= 3 && reflections >= 3, { windows, reflections });
check('there is one world: no picker, no weather', await js(`!document.querySelector('[data-world-kind], [data-world-try]')`));
await shot('worlds');
await chapter('time', 500);
const gone = await until(`Number(getComputedStyle(document.querySelector('[data-landing]')).getPropertyValue('--world-mix') || 0) < 0.02`, 15000);
check('leaving the chapter fades it back to the grid', gone, { mix: await mix() });

// ── 14 Script: the console, as its frame writes it, takes spatil msg too ──
await chapter('script');
const w3 = await rectOf('[data-key="window-3"]');
// The console speaks in page coordinates, so Window 3 keeps its depth and steps sideways.
await say('{"command": "scene_state"}');
const [x3, , z3] = await js(`JSON.parse(document.querySelector('[data-log]').lastElementChild.textContent).data.windows.find((w) => w.id === 3).position`);
const viaMsg = await say(`spatil msg move 3 ${(x3 + 0.3).toFixed(2)} 0.05 ${z3}`);
const w3after = await rectOf('[data-key="window-3"]');
check('a spatil msg line shows its JSON and moves Window 3', viaMsg[0].startsWith('via') && viaMsg[0].includes('"window_id": 3') && Math.abs(w3after.x - w3.x) > 20, { viaMsg, before: w3.x, after: w3after.x });
const bad = await say("spatil msg move 'unclosed");
check('a bad line answers with an error', bad.at(-1).startsWith('err'), bad);
await say('{"command": "reset_view"}');

// ── 16 Get: See everything opens the whole track ──
await chapter('get');
await js(`document.querySelector('[data-see-everything]').click()`);
check('See everything shows the whole track', await until("document.querySelector('[data-landing]').hasAttribute('data-overview')", 3000));
await c.key('Escape', 'Escape');

check('no console errors', errors.length === 0);
await c.close();
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
process.exit(ok ? 0 : 1);
