// Compiles every shader the page uses with Chrome's own WebGPU compiler, which refuses things
// native wgpu accepts.
// node tools/wgsl.mjs BASE_URL
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chrome } from './cdp.mjs';

const crates = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../crates');
const c = await chrome({ webgpu: true });
// WebGPU needs a secure origin, which localhost is; a page with no scene leaves the GPU to this.
await c.go(`${process.argv[2]}/fonts/OFL.txt`);
await c.js(`(async () => { window.device = await (await navigator.gpu.requestAdapter()).requestDevice(); })()`);
const checks = {};
const notes = {};
for (const crate of ['spatil-hud', 'spatil-web']) {
  const dir = path.join(crates, crate, 'src/shaders');
  for (const file of readdirSync(dir).filter((f) => f.endsWith('.wgsl'))) {
    const code = readFileSync(path.join(dir, file), 'utf8');
    const errors = await c.js(`(async () => {
      const info = await window.device.createShaderModule({ code: ${JSON.stringify(code)} }).getCompilationInfo();
      return info.messages.filter((m) => m.type === 'error').map((m) => m.lineNum + ': ' + m.message.slice(0, 200));
    })()`);
    const name = `${file} compiles in a browser`;
    checks[name] = errors?.length === 0;
    if (errors?.length !== 0) notes[name] = errors ?? 'no answer from WebGPU';
  }
}
await c.close();
const ok = Object.values(checks).every(Boolean);
console.log(JSON.stringify({ ok, checks, notes }, null, 1));
process.exit(ok ? 0 : 1);
