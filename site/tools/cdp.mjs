// Headless Chrome over the DevTools protocol, for the site's browser checks and its posters.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const VK = { Escape: 27, '/': 191, '?': 191, ArrowLeft: 37, ArrowRight: 39, Enter: 13 };

/** Starts Chrome at `width`×`height`; `webgl` and `webgpu` give it SwiftShader, so each works with no GPU. */
export async function chrome({ width = 1440, height = 900, webgl = false, webgpu = false } = {}) {
  const profile = mkdtempSync(path.join(tmpdir(), 'site-chrome-'));
  const port = 9800 + Math.floor(Math.random() * 400);
  const flags = webgl || webgpu ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] : [];
  if (webgpu) flags.push('--enable-unsafe-webgpu', '--use-webgpu-adapter=swiftshader');
  const proc = spawn('google-chrome-stable', [
    '--headless=new', `--user-data-dir=${profile}`, `--remote-debugging-port=${port}`, '--no-first-run',
    `--window-size=${width},${height}`, '--hide-scrollbars', ...flags, 'about:blank',
  ], { stdio: 'ignore' });
  const close = async () => {
    proc.kill();
    await sleep(300);
    rmSync(profile, { recursive: true, force: true });
  };

  let target;
  for (let i = 0; i < 50 && !target; i++) {
    await sleep(200);
    try {
      target = (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === 'page');
    } catch {}
  }
  if (!target) {
    await close();
    throw new Error('chrome did not start');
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
  const key = async (k, code = k, extra = {}) => {
    const base = { key: k, code, windowsVirtualKeyCode: VK[k], nativeVirtualKeyCode: VK[k], ...extra };
    await send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...base });
    if (k.length === 1) await send('Input.dispatchKeyEvent', { type: 'char', text: k, ...base });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...base });
  };
  const mouse = (type, x, y, extra = {}) => send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: type === 'mouseReleased' ? 0 : 1, clickCount: 1, ...extra });
  const capture = async (file, format = 'png', quality, clip) => {
    const img = await send('Page.captureScreenshot', { format, ...(quality ? { quality } : {}), ...(clip ? { clip: { scale: 1, ...clip } } : {}) });
    writeFileSync(file, Buffer.from(img.data, 'base64'));
  };
  const go = async (url) => {
    await send('Page.navigate', { url });
    await until("document.readyState === 'complete'");
    await sleep(300);
  };

  await send('Runtime.enable');
  await send('Log.enable');
  await send('Page.enable');
  await send('Network.enable');
  return { send, js, until, key, mouse, capture, go, errors, loaded, close };
}
