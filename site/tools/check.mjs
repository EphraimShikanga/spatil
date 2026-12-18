// Drives the built site in headless Chrome: the orb and its card, search, keys, the persisted orb
// across client-side navigation, the reading theme, and console errors.
// node tools/check.mjs BASE_URL [screenshot_dir]
import path from 'node:path';
import { chrome, sleep } from './cdp.mjs';

const [base, shots] = process.argv.slice(2);
const c = await chrome();
const { send, js, until, key, errors, loaded } = c;
const finish = async (code) => {
  await c.close();
  process.exit(code);
};
const shot = async (name) => {
  if (shots) await c.capture(path.join(shots, `${name}.png`));
};
const go = (url) => c.go(base + url);

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });

const checks = {};
const check = (name, ok) => (checks[name] = !!ok);

await go('/');
check('landing is dark', (await js('document.documentElement.dataset.theme')) === 'dark');
const now = await js("(() => { const d = new Date(); return String(d.getHours()).padStart(2,'0') + ':' + String(d.getMinutes()).padStart(2,'0'); })()");
check('orb reads the clock', (await js("document.querySelector('button[data-orb]').getAttribute('aria-label')")) === `Menu, ${now}`);
await shot('landing');

await go('/docs/start/first-session/');
check('docs follow a dark system', (await js('document.documentElement.dataset.theme')) === 'dark');
await shot('docs-dark');

await js("document.querySelector('button[data-orb]').click()");
check('orb opens its card', await until("!document.querySelector('[data-card]').hidden && document.querySelector('button[data-orb]').getAttribute('aria-expanded') === 'true'"));
await sleep(400);
check('search field takes focus', await js("document.activeElement === document.querySelector('[data-card] input')"));
await shot('card');
await send('Input.insertText', { text: 'gestures' });
check('search finds pages', await until("document.querySelectorAll('[data-card] [data-hits] li').length > 0", 6000));
await shot('card-search');
await key('Escape');
check('Esc closes the card', await until("document.querySelector('button[data-orb]').getAttribute('aria-expanded') === 'false'"));

await js("window.__orb = document.querySelector('button[data-orb]')");
await js("document.querySelector('.side a[href=\"/docs/configure/input/\"]').click()");
check('client router navigates', await until("location.pathname === '/docs/configure/input/'"));
await sleep(500);
check('orb persists across pages', await js("document.querySelector('button[data-orb]') === window.__orb"));

await js('document.activeElement.blur()');
await key('/', 'Slash');
check('/ focuses the docs search', await until("document.activeElement === document.querySelector('[data-variant=\"header\"] input')"));
await js('document.activeElement.blur()');
await key('?', 'Slash', { modifiers: 8 });
check('? lists the keys', await until("document.querySelector('[data-keys]').open"));
await shot('keys');
await key('Escape');
check('Esc closes the keys', await until("!document.querySelector('[data-keys]').open"));

await js("document.querySelector('button[data-orb]').click()");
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
await js("document.querySelector('button[data-orb]').click()");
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
await finish(ok ? 0 : 1);
