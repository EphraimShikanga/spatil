// Captures Spatil's own scene for each part of the site as its Open Graph picture, into public/og.
// Run after a build (it serves dist); build again afterwards so dist carries the new pictures.
import { mkdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { chrome, sleep } from './cdp.mjs';
import { serveDist, site } from './serve.mjs';

const out = path.join(site, 'public', 'og');
// The scenes need 640 px of height, so the shot is taken larger and scaled to 1200 × 630.
const [W, H] = [1440, 756];
const server = await serveDist();
const c = await chrome({ width: W, height: H, webgl: true });
await c.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'no-preference' }] });
await c.send('Emulation.setDeviceMetricsOverride', { width: W, height: H, deviceScaleFactor: 1, mobile: false });

const hide = (selectors) =>
  c.js(`(() => { const s = document.createElement('style'); s.textContent = ${JSON.stringify(`${selectors} { visibility: hidden !important; }`)}; document.head.append(s); })()`);

const title = (text) =>
  c.js(`(() => {
    const t = document.createElement('div');
    t.style.cssText = 'position:fixed;inset:0;z-index:99999;pointer-events:none;background:linear-gradient(170deg, rgba(10,10,12,0.9) 0%, rgba(10,10,12,0.5) 30%, transparent 55%)';
    t.innerHTML = '<div style="position:absolute;left:76px;top:66px;font-family:var(--sans);color:#f2f4f8"><div style="font-size:30px;font-weight:600;color:#9aa3af">Spatil</div><div style="font-size:76px;font-weight:500;letter-spacing:-0.02em;line-height:1.05;margin-top:8px">${text}</div></div>';
    document.body.append(t);
  })()`);

async function shoot(name) {
  mkdirSync(out, { recursive: true });
  const file = path.join(out, `${name}.jpg`);
  await c.capture(file, 'jpeg', 84, { x: 0, y: 0, width: W, height: H, scale: 1200 / W });
  console.log(`${name}.jpg ${Math.round(statSync(file).size / 1024)} KiB`);
}

async function open(url, flag) {
  await c.go(`${server.base}${url}${url.includes('?') ? '&' : '?'}webgl`);
  if (!(await c.until(`document.documentElement.dataset.${flag} === 'on'`, 30000))) throw new Error(`${url}: the scene did not start`);
  await sleep(2500);
}

try {
  await open('/', 'live');
  await hide('.orb-root, .counter, .corner-scene');
  await shoot('landing');

  await open('/atlas/', 'atlas');
  await hide('.orb-root, header, .intro');
  await title('The Atlas');
  await shoot('atlas');

  await open('/roadmap/', 'atlas');
  await hide('.orb-root, header, .intro, [data-roadmap-label], .deck-label');
  await title('The roadmap');
  await shoot('roadmap');

  await open('/docs/', 'map');
  await hide('.orb-root, .top, .intro, .chart, .header-search, .label');
  await title('Docs');
  await shoot('docs');
  const sections = await c.js("[...document.querySelectorAll('.chart [data-fly]')].map((b) => [b.dataset.fly, b.textContent.trim()])");
  const slugs = await c.js("[...document.querySelectorAll('.world .section')].map((s) => s.querySelector('[data-map-pane][href]')?.getAttribute('href')?.split('/')[2] ?? '')");
  for (const [n, name] of sections) {
    const slug = slugs[Number(n)];
    if (!slug) continue;
    await c.js(`document.querySelector('[data-fly="${n}"]').click()`);
    await sleep(2200);
    await c.js("document.querySelectorAll('body > div[style*=\"z-index:99999\"], body > div[style*=\"z-index: 99999\"]').forEach((e) => e.remove())");
    await title(`Docs: ${name}`);
    await shoot(`docs-${slug}`);
  }
} catch (err) {
  console.error('og:', err.message);
  process.exitCode = 1;
}
if (c.errors.length) console.error('console errors:', c.errors);
await c.close();
server.close();
process.exit(process.exitCode ?? (c.errors.length ? 1 : 0));
