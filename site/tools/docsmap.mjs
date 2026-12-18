// Drives the docs map and a docs page in headless Chrome: the pages as windows in Spatil's scene,
// legible and apart, Strata and Aether from the orb, flying in and back out with Esc, the pinned sidebar, the orb's corner per page, and the plain list without motion.
// node tools/docsmap.mjs BASE_URL [screenshot_dir]
import path from 'node:path';
import { chrome, sleep } from './cdp.mjs';

const [base, shots] = process.argv.slice(2);
const c = await chrome({ webgl: true });
const { send, js, until, key, mouse, errors } = c;
const shot = async (name) => {
  if (shots) await c.capture(path.join(shots, `${name}.png`));
};
const checks = {};
const check = (name, ok) => (checks[name] = !!ok);
const size = (width, height, mobile = false) => send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile });
const motion = (value) => send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'dark' }, { name: 'prefers-reduced-motion', value }] });
const orb = () => js('document.documentElement.dataset.orb ?? "centre"');

await motion('no-preference');
await size(1440, 900);
await c.go(`${base}/docs/`);
await until(() => js('document.documentElement.dataset.map === "on"'), 60000);
await sleep(2500);
await shot('map');
const panes = JSON.parse(
  await js(`JSON.stringify((() => {
    const at = document.querySelector('[data-fly][aria-current=true]').dataset.fly;
    const own = [...document.querySelectorAll('.pane')].filter((p) => p.dataset.group === at);
    const boxes = own.map((p) => p.getBoundingClientRect());
    return {
      n: boxes.length,
      whole: boxes.every((b) => b.left >= 0 && b.right <= innerWidth && b.top >= 0 && b.bottom <= innerHeight),
      wide: Math.min(...boxes.map((b) => b.width)),
      apart: boxes.every((a, i) => boxes.every((b, j) => i >= j || a.right <= b.left + 1 || b.right <= a.left + 1 || a.bottom <= b.top + 1 || b.bottom <= a.top + 1)),
      intro: document.querySelector('.intro').getBoundingClientRect().bottom < Math.min(...boxes.map((b) => b.top)),
      shown: own.every((p) => p.style.visibility === 'visible'),
    };
  })())`),
);
check('every page stands in the scene', panes.n > 0 && panes.shown);
check('panes are whole on the screen', panes.whole);
check('panes are wide enough to read', panes.wide >= 130);
check('panes stand clear of each other', panes.apart);
check('the intro stands clear of the panes', panes.intro);
check('the orb stands at the bottom centre on the map', (await orb()) === 'centre');

await js("document.documentElement.dataset.scene = 'aether'");
await sleep(2500);
await shot('map-aether');
check('the orb switches the map to Aether', (await js('document.querySelector("[data-map-canvas]") && document.documentElement.dataset.map')) === 'on');
await js("document.documentElement.dataset.scene = 'strata'");
await sleep(1500);
// Inside a constellation: the keys reach every page in it, never leave it, and Esc comes back out.
const group = () => js('document.querySelector("[data-fly][aria-current=true]")?.dataset.fly');
const framed = () => js('document.activeElement?.closest?.("[data-map-pane]")?.getAttribute("href") ?? ""');
const count = Number(await js('document.querySelectorAll(".pane[data-group=\'0\']").length'));
await key('ArrowDown');
await sleep(1500);
const seen = new Set([await framed()]);
for (let k = 0; k < count + 2; k++) {
  await key('Tab');
  await sleep(1200);
  seen.add(await framed());
}
check('Tab visits every page of the constellation', seen.size === count && !seen.has(''));
const arrowed = new Set();
for (const k of ['ArrowRight', 'ArrowUp', 'ArrowLeft', 'ArrowDown', 'ArrowRight', 'ArrowRight', 'ArrowUp', 'ArrowUp']) {
  await key(k);
  await sleep(1000);
  arrowed.add(await framed());
}
check('the arrows move between pages and stay in the constellation', arrowed.size >= 3 && (await group()) === '0');
await shot('map-framed');
await key('Escape');
await sleep(1500);
check('Esc comes back out of the constellation', !(await js('document.querySelector("[data-map]").hasAttribute("data-framed")')));
const far = 'document.querySelector(".pane[data-group=\'1\']")';
const target = await js(`${far}.getAttribute("href")`);
await js(`${far}.click()`);
await sleep(2500);
check('a click on a far constellation travels there', (await js('document.querySelector("[data-fly][aria-current=true]")?.dataset.fly')) === '1' && (await js('location.pathname')) === '/docs/');
await key('ArrowLeft');
await sleep(2000);
check('arrow keys travel between constellations', (await js('document.querySelector("[data-fly][aria-current=true]")?.dataset.fly')) === '0');
await key('ArrowRight');
await sleep(2000);
await shot('map-travelled');
await js(`${far}.click()`);
await until(() => js(`location.pathname === ${JSON.stringify(target)}`));
check('a click opens the page out of its window', true);
check('the orb moves to a corner beside the centred docs text', (await orb()) === 'bottom_right');
await js('scrollTo(0, document.body.scrollHeight)');
await sleep(300);
await shot('page-scrolled');
check('the header stays put as the page scrolls', Number(await js('document.querySelector(".top").getBoundingClientRect().top')) === 0);
check('the sidebar stays put below it', Number(await js('document.querySelector(".side").getBoundingClientRect().top')) >= Number(await js('document.querySelector(".top").getBoundingClientRect().bottom')) - 1);
await key('Escape');
await until(() => js('location.pathname === "/docs/"'));
await sleep(800);
check('Esc flies back out to the map', true);
check('the map comes back to the page left', (await js('document.activeElement?.getAttribute("href")')) === target);
await sleep(1500);
check('the map is at rest after flying out', !(await js('!!document.querySelector(".pane.presented")')));
check('the orb is back at the bottom centre', (await orb()) === 'centre');
// A real click: it focuses the page as well, and must open it rather than fly up to it.
const [cx, cy, href] = JSON.parse(await js(`JSON.stringify((() => { const at = document.querySelector('[data-fly][aria-current=true]').dataset.fly; const p = [...document.querySelectorAll('.pane')].find((p) => p.dataset.group === at && p.tagName === 'A' && p.style.visibility === 'visible'); const b = p.getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2, p.getAttribute('href')]; })())`));
await mouse('mouseMoved', cx, cy, { buttons: 0 });
await mouse('mousePressed', cx, cy);
await sleep(80);
await mouse('mouseReleased', cx, cy);
check('a click on a page opens it', await until(`location.pathname === ${JSON.stringify(href)}`, 8000));
await c.go(`${base}/docs/`);
await until(() => js('document.documentElement.dataset.map === "on"'), 60000);
await sleep(1500);

for (const [url, want] of [['/', 'centre'], ['/atlas/', 'centre'], ['/roadmap/', 'centre'], ['/changelog/', 'bottom_right'], ['/404.html', 'bottom_right']]) {
  await c.go(base + url);
  await sleep(400);
  check(`the orb on ${url} is ${want}`, (await orb()) === want);
}

await motion('reduce');
await c.go(`${base}/docs/`);
await sleep(400);
check('without motion the map is a plain list', (await js('document.documentElement.dataset.map ?? "off"')) === 'off');
await motion('no-preference');
await size(390, 844, true);
await c.go(`${base}/docs/`);
await sleep(400);
await shot('map-phone');
check('a phone gets the plain list', (await js('document.documentElement.dataset.map ?? "off"')) === 'off');
await c.go(base + target);
await sleep(300);
check('a phone sidebar scrolls with the page', (await js('getComputedStyle(document.querySelector(".side")).position')) === 'static');

check('no script errors', !errors.some((e) => !e.startsWith('[network]')));
console.log(JSON.stringify({ checks, errors }, null, 1));
await c.close();
