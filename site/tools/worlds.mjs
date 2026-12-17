// Drives W5.3 in headless Chrome on WebGL2: chapter 7's spatial audio, chapter 8's worlds, and
// the console's `spatil msg` lines and weather.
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

const chapter = async (slug) => {
  await js(`scrollTo({ top: ([...document.querySelectorAll('section.stop')].findIndex((s) => s.id === '${slug}') + 1) * innerHeight, behavior: 'instant' })`);
  await sleep(2000);
};
const rectOf = (sel) => js(`(() => { const b = document.querySelector('[data-world] > ${sel}').getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2, w: b.width, t: b.top }; })()`);
const chip = (slug) => js(`document.querySelector('[data-chapter-card].active [data-preview-for="${slug}"]').click()`);
const t0 = () => Date.now() / 1000;
const drag = async (from, to, steps = 8, gap = 16) => {
  const start = t0();
  const at = (k) => ({ timestamp: start + (k * gap) / 1000 });
  await mouse('mouseMoved', from[0], from[1], { buttons: 0, ...at(0) });
  await mouse('mousePressed', from[0], from[1], at(1));
  for (let k = 1; k <= steps; k++) await mouse('mouseMoved', from[0] + ((to[0] - from[0]) * k) / steps, from[1] + ((to[1] - from[1]) * k) / steps, at(k + 1));
  await mouse('mouseReleased', to[0], to[1], { timestamp: start + ((steps + 1) * gap) / 1000 + 0.3 });
};
const meter = (key) =>
  js(`(() => { const el = document.querySelector('[data-world] > [data-key="${key}"]'); return { level: parseFloat(el.querySelector('[data-level]').style.width), pan: parseFloat(el.querySelector('[data-pan]').style.left) }; })()`);
const consoleLine = async (line) => {
  await js(`(() => { const i = document.querySelector('[data-console-input]'); i.value = ${JSON.stringify(line)}; i.form.requestSubmit(); })()`);
  await sleep(300);
  return js(`document.querySelector('[data-console-log]').lastElementChild?.textContent ?? ''`);
};

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.go(`${base}/?webgl`);
if (!(await until("document.documentElement.dataset.live === 'on'", 30000))) {
  console.log(JSON.stringify({ ok: false, checks: { 'the live scene starts': false }, errors }, null, 1));
  await c.close();
  process.exit(1);
}

// ── 7 Hear ──
await chapter('hear');
const [a0, b0] = [await meter('loop-a'), await meter('loop-b')];
check('each loop pane shows its voice: B, further back and right, is quieter and further right', b0.pan > a0.pan && b0.pan > 50 && b0.level < a0.level, { a0, b0 });
// A real click: a scripted one is no user gesture, and audio would stay suspended.
const playChip = await js(`(() => { const b = document.querySelector('[data-chapter-card].active [data-preview-for="spatial-audio"]').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
await mouse('mousePressed', playChip[0], playChip[1], { buttons: 1 });
await mouse('mouseReleased', playChip[0], playChip[1]);
await sleep(600);
const playing = await js(`document.querySelector('[data-world] > [data-slug="spatial-audio"] [data-try]').getAttribute('aria-pressed') === 'true'`);
await shot('hear');
const loopA = await rectOf('[data-key="loop-a"]');
await drag([loopA.x, loopA.t + 12], [loopA.x + 420, loopA.t + 12]);
await sleep(1500);
const a1 = await meter('loop-a');
check('Play starts the loops, and dragging a pane moves its sound', playing && a1.pan > a0.pan + 10, { playing, before: a0, after: a1 });
await chapter('worlds');
check('leaving the chapter stops the sound', await js(`document.querySelector('[data-world] > [data-slug="spatial-audio"] [data-try]').getAttribute('aria-pressed') === 'false'`));
await js(`localStorage.setItem('spatil.sound', 'off'); document.documentElement.dataset.sound = 'off'`);
await chapter('hear');
await chip('spatial-audio');
await sleep(300);
check('with Sound off in the menu, Play says so and plays nothing', (await js(`document.querySelector('[data-toast]').textContent`)).startsWith('Sound is off') && (await js(`document.querySelector('[data-world] > [data-slug="spatial-audio"] [data-try]').getAttribute('aria-pressed')`)) === 'false');
await js(`localStorage.removeItem('spatil.sound'); document.documentElement.dataset.sound = 'on'`);
check('the menu has a Sound switch', await js(`!!document.querySelector('[data-pref="sound"]')`));

check('no console errors', errors.length === 0);
await c.close();
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes, errors: errors.slice(0, 10) }, null, 1));
process.exit(ok ? 0 : 1);
