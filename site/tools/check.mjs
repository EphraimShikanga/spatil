// Drives the built site in headless Chrome: the orb and its card, search, keys, the persisted orb
// across client-side navigation, the reading theme, and console errors.
// node tools/check.mjs BASE_URL [screenshot_dir]
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

const [base, shots] = process.argv.slice(2);
const profile = mkdtempSync(path.join(tmpdir(), 'site-chrome-'));
const port = 9800 + Math.floor(Math.random() * 400);
const chrome = spawn('google-chrome-stable', [
  '--headless=new', `--user-data-dir=${profile}`, `--remote-debugging-port=${port}`, '--no-first-run',
  '--window-size=1440,900', '--hide-scrollbars', 'about:blank',
], { stdio: 'ignore' });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const finish = (code) => {
  chrome.kill();
  setTimeout(() => {
    rmSync(profile, { recursive: true, force: true });
    process.exit(code);
  }, 300);
};

let target;
for (let i = 0; i < 50 && !target; i++) {
  await sleep(200);
  try {
    target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
  } catch {}
}
if (!target) {
  console.error('chrome did not start');
  finish(2);
}

const ws = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((r) => ws.addEventListener('open', r, { once: true }));
let id = 0;
const pending = new Map();
const errors = [];
const loaded = [];
ws.addEventListener('message', (e) => {
  const msg = JSON.parse(e.data);
  if (msg.id && pending.has(msg.id)) {
    pending.get(msg.id)(msg.result ?? msg.error);
    pending.delete(msg.id);
  }
  if (msg.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(msg.params.type))
    errors.push(msg.params.args.map((a) => a.value ?? a.description).join(' '));
  if (msg.method === 'Log.entryAdded' && msg.params.entry.level === 'error') errors.push(`[${msg.params.entry.source}] ${msg.params.entry.text}`);
  if (msg.method === 'Runtime.exceptionThrown') errors.push(msg.params.exceptionDetails.exception?.description ?? msg.params.exceptionDetails.text);
  if (msg.method === 'Network.requestWillBeSent') loaded.push(msg.params.request.url);
});
const send = (method, params = {}) =>
  new Promise((r) => {
    const n = ++id;
    pending.set(n, r);
    ws.send(JSON.stringify({ id: n, method, params }));
  });
const js = async (expression) => (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }))?.result?.value;
const until = async (expression, ms = 4000) => {
  for (let t = 0; t < ms; t += 100) {
    if (await js(expression)) return true;
    await sleep(100);
  }
  return false;
};
const VK = { Escape: 27, '/': 191, '?': 191 };
const key = async (k, code = k, extra = {}) => {
  const base = { key: k, code, windowsVirtualKeyCode: VK[k], nativeVirtualKeyCode: VK[k], ...extra };
  await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...base });
  if (k.length === 1) await send('Input.dispatchKeyEvent', { type: 'char', text: k, ...base });
  await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
};
const shot = async (name) => {
  if (!shots) return;
  const png = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(path.join(shots, `${name}.png`), Buffer.from(png.data, 'base64'));
};
const go = async (url) => {
  await send('Page.navigate', { url: base + url });
  await until("document.readyState === 'complete'");
  await sleep(300);
};

await send('Runtime.enable');
await send('Log.enable');
await send('Page.enable');
await send('Network.enable');
await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });

const checks = {};
const check = (name, ok) => (checks[name] = !!ok);

await go('/');
check('landing is dark', (await js('document.documentElement.dataset.theme')) === 'dark');
const now = await js("(() => { const d = new Date(); return String(d.getHours()).padStart(2,'0') + ':' + String(d.getMinutes()).padStart(2,'0'); })()");
check('orb reads the clock', (await js("document.querySelector('[data-orb]').getAttribute('aria-label')")) === `Menu, ${now}`);
await shot('landing');

await go('/docs/start/first-session/');
check('docs follow a dark system', (await js('document.documentElement.dataset.theme')) === 'dark');
await shot('docs-dark');

await js("document.querySelector('[data-orb]').click()");
check('orb opens its card', await until("!document.querySelector('[data-card]').hidden && document.querySelector('[data-orb]').getAttribute('aria-expanded') === 'true'"));
await sleep(400);
check('search field takes focus', await js("document.activeElement === document.querySelector('[data-card] input')"));
await shot('card');
await send('Input.insertText', { text: 'gestures' });
check('search finds pages', await until("document.querySelectorAll('[data-card] [data-hits] li').length > 0", 6000));
await shot('card-search');
await key('Escape');
check('Esc closes the card', await until("document.querySelector('[data-orb]').getAttribute('aria-expanded') === 'false'"));

await js("window.__orb = document.querySelector('[data-orb]')");
await js("document.querySelector('.side a[href=\"/docs/configure/input/\"]').click()");
check('client router navigates', await until("location.pathname === '/docs/configure/input/'"));
await sleep(500);
check('orb persists across pages', await js("document.querySelector('[data-orb]') === window.__orb"));

await js('document.activeElement.blur()');
await key('/', 'Slash');
check('/ focuses the docs search', await until("document.activeElement === document.querySelector('[data-variant=\"header\"] input')"));
await js('document.activeElement.blur()');
await key('?', 'Slash', { modifiers: 8 });
check('? lists the keys', await until("document.querySelector('[data-keys]').open"));
await shot('keys');
await key('Escape');
check('Esc closes the keys', await until("!document.querySelector('[data-keys]').open"));

await js("document.querySelector('[data-orb]').click()");
await until("!document.querySelector('[data-card]').hidden");
await js("document.querySelector('[data-pref=\"theme\"]').click()");
check('Light pages switches the theme', (await js('document.documentElement.dataset.theme')) === 'light');
await key('Escape');
await js("document.querySelector('.side a[href=\"/docs/configure/reference/\"]').click()");
await until("location.pathname === '/docs/configure/reference/'");
await sleep(500);
check('the theme survives navigation', (await js('document.documentElement.dataset.theme')) === 'light');
await shot('reference-light');
await go('/');
check('the landing stays dark', (await js('document.documentElement.dataset.theme')) === 'dark');

await go('/docs/configure/keybindings/');
await js("document.querySelector('[data-orb]').click()");
await until("!document.querySelector('[data-card]').hidden");
await js("document.querySelector('[data-pref=\"motion\"]').click()");
check('Reduced motion sets data-motion', (await js('document.documentElement.dataset.motion')) === 'reduce');

await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
await go('/');
await shot('landing-phone');
await go('/docs/start/familiar/');
await shot('docs-phone');

const origin = new URL(base).origin;
const external = loaded.filter((u) => /^https?:/.test(u) && !u.startsWith(origin));
check('no external requests', external.length === 0);
check('no console errors', errors.length === 0);

const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, errors: errors.slice(0, 10), external: external.slice(0, 10) }, null, 1));
finish(ok ? 0 : 1);
