// Drives the built site in headless Chrome: the orb and its card, search, keys, the persisted orb
// across client-side navigation, dark docs on a light system, and console errors.
// node tools/check.mjs BASE_URL [screenshot_dir]
import { readFileSync } from 'node:fs';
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

await send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }, { name: 'prefers-reduced-motion', value: 'no-preference' }] });

const checks = {};
const check = (name, ok) => (checks[name] = !!ok);

await go('/');
check('landing is dark', (await js('document.documentElement.dataset.theme')) === 'dark');
const now = await js("(() => { const d = new Date(); return String(d.getHours()).padStart(2,'0') + ':' + String(d.getMinutes()).padStart(2,'0'); })()");
check('orb reads the clock', (await js("document.querySelector('button[data-orb]').getAttribute('aria-label')")) === `Menu, ${now}`);
await shot('landing');
check('the orb offers no Home on the landing', await js("document.querySelector('[data-orb-home]').hidden"));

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
check('away from the landing, the orb offers Home', await js("!document.querySelector('[data-orb-home]').hidden && document.querySelector('[data-orb-home]').getAttribute('href') === '/'"));

await js('document.activeElement.blur()');
await key('/', 'Slash');
check('/ focuses the docs search', await until("document.activeElement === document.querySelector('[data-variant=\"header\"] input')"));
await js('document.activeElement.blur()');
await key('?', 'Slash', { modifiers: 8 });
check('? lists the keys', await until("document.querySelector('[data-keys]').open"));
await shot('keys');
await key('Escape');
check('Esc closes the keys', await until("!document.querySelector('[data-keys]').open"));

await js("document.querySelector('.side a[href=\"/docs/configure/reference/\"]').click()");
await until("location.pathname === '/docs/configure/reference/'");
await sleep(500);
check('the docs stay dark, even when the system is light', (await js('document.documentElement.dataset.theme')) === 'dark' && !(await js('!!document.querySelector(\'[data-pref="theme"]\')')));

await go('/docs/configure/keybindings/');
await js("document.querySelector('button[data-orb]').click()");
await until("!document.querySelector('[data-card]').hidden");
await js("document.querySelector('[data-pref=\"motion\"]').click()");
check('Reduced motion sets data-motion', (await js('document.documentElement.dataset.motion')) === 'reduce');

const ipc = JSON.parse(readFileSync(new URL('../src/data/ref/ipc.json', import.meta.url)));
const commands = ipc.groups.flatMap((g) => g.commands.map((c) => c.name));
await go('/docs/build/scripting/');
check('the scripting page lists every command', (await js(`JSON.stringify([...document.querySelectorAll('article[id^="command-"]')].map((a) => a.id.slice(8)))`)) === JSON.stringify(commands));
check('each command shows its spatil msg line', (await js(`document.querySelectorAll('[data-ipc-example]').length`)) === commands.length);
await go('/docs/reference/protocols/');
check('the protocols page lists xdg_wm_base', await js(`[...document.querySelectorAll('td code')].some((c) => c.textContent === 'xdg_wm_base')`));
await go('/docs/');
check('the docs map shows the new sections', await js(`['/docs/build/scripting/', '/docs/contribute/architecture/', '/docs/reference/faq/'].every((h) => document.querySelector('a[href="' + h + '"]'))`));
check('the docs map still lists the changelog', await js(`!!document.querySelector('a[href="/changelog/"]')`));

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
