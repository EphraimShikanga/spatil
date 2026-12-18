// Opens every kind of page in Chromium and Firefox, uses its interactive parts, and reports errors.
// node tools/browsers.mjs BASE_URL [chromium,firefox]
import { chromium, firefox } from 'playwright';
import { existsSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';

const [base, which = 'chromium,firefox'] = process.argv.slice(2);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Playwright's own Chromium if it has one, else any Chromium already in its cache.
function chromiumPath() {
  const cache = path.join(homedir(), '.cache/ms-playwright');
  if (!existsSync(cache)) return undefined;
  for (const d of readdirSync(cache).filter((d) => /^chromium-\d+$/.test(d)).sort().reverse()) {
    const exe = path.join(cache, d, 'chrome-linux64/chrome');
    if (existsSync(exe)) return exe;
  }
}

const PAGES = [
  ['/', async (p) => {
    await sleep(3000);
    return { live: await p.evaluate(() => document.documentElement.dataset.live ?? '') };
  }],
  ['/docs/', async (p) => {
    await sleep(2500);
    return { map: await p.evaluate(() => document.documentElement.dataset.map ?? 'list') };
  }],
  ['/docs/start/install/', async (p) => ({ h1: await p.textContent('h1') })],
  ['/docs/configure/reference/', async (p) => {
    const input = p.locator('[data-preview-key="shell.familiar_accent"] input');
    await input.evaluate((i) => { i.value = '#ff0000'; i.dispatchEvent(new Event('input')); });
    return { preview: await p.textContent('[data-preview-key="shell.familiar_accent"] [data-line]') };
  }],
  ['/docs/configure/keybindings/', async (p) => {
    await p.click('[data-kb] [data-sym="q"]');
    return { key: (await p.textContent('[data-readout]')).trim() };
  }],
  ['/docs/build/scripting/', async (p) => {
    const input = p.locator('#command-look_at input');
    await input.fill('spatil msg look_at 1 0 -4');
    await p.waitForFunction(() => document.querySelector('#command-look_at [data-ipc-wire]').textContent.includes('[1,0,-4]'), null, { timeout: 20000 }).catch(() => {});
    return { wire: await p.textContent('#command-look_at [data-ipc-wire]') };
  }],
  ['/atlas/', async (p) => {
    await sleep(3000);
    return { atlas: await p.evaluate(() => document.documentElement.dataset.atlas ?? 'lists') };
  }],
  ['/roadmap/', async (p) => {
    await sleep(2500);
    return { atlas: await p.evaluate(() => document.documentElement.dataset.atlas ?? 'lists') };
  }],
  ['/changelog/', async (p) => ({ h1: await p.textContent('h1') })],
  ['/features/minimap/', async (p) => ({ h1: await p.textContent('h1') })],
  ['/404.html', async (p) => {
    await sleep(1200);
    return { closed: await p.evaluate(() => document.querySelector('[data-closing]').classList.contains('closed')) };
  }],
];

// What each page must show; the scenes may stay lists where a browser has no GPU.
const EXPECT = {
  '/docs/configure/reference/': (r) => r.preview === 'familiar_accent = "#ff0000"',
  '/docs/configure/keybindings/': (r) => r.key?.includes('close_window'),
  '/docs/build/scripting/': (r) => r.wire === '{"command":"look_at","args":[1,0,-4]}',
  '/404.html': (r) => r.closed === true,
};

const report = {};
let ok = true;
for (const name of which.split(',')) {
  const type = name === 'firefox' ? firefox : chromium;
  const browser = await type.launch(name === 'chromium' ? { executablePath: chromiumPath() } : {});
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(`${page.url()}: ${e.message}`));
  page.on('console', (m) => m.type() === 'error' && errors.push(`${page.url()}: ${m.text()}`));
  const seen = {};
  for (const [url, run] of PAGES) {
    try {
      await page.goto(base + url, { waitUntil: 'load' });
      seen[url] = await run(page);
      if (EXPECT[url] && !EXPECT[url](seen[url])) {
        seen[url].wrong = true;
        ok = false;
      }
    } catch (e) {
      seen[url] = { failed: String(e.message ?? e).split('\n')[0] };
      ok = false;
    }
  }
  report[name] = { version: browser.version(), pages: seen, errors };
  if (errors.length) ok = false;
  await browser.close();
}
console.log(JSON.stringify({ ok, report }, null, 1));
process.exit(ok ? 0 : 1);
