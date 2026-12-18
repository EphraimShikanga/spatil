// Picks Spatil's wasm build for this browser and loads it: the one scene the landing and the docs map share.
import type { Module } from './live';

/** Floats per pane from `Spatil.panes()`. */
export const STRIDE = 20;

/** Chromium on Linux: its WebGPU canvas hands Vulkan images too small for some canvas sizes, so the scene draws nothing. */
function brokenWebGpu(): boolean {
  const ua = navigator.userAgent;
  return /Linux/.test(ua) && !/Android|CrOS/.test(ua) && /Chrome\//.test(ua);
}

export async function pickBuild(): Promise<'webgpu' | 'webgl'> {
  const gpu = (navigator as Navigator & { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  const ask = new URLSearchParams(location.search);
  if (gpu && !ask.has('webgl') && (ask.has('webgpu') || !brokenWebGpu())) {
    try {
      if (await gpu.requestAdapter()) return 'webgpu';
    } catch {
      /* no adapter: WebGL2 */
    }
  }
  return 'webgl';
}

export async function loadSpatil(): Promise<{ mod: Module; build: 'webgpu' | 'webgl' }> {
  const build = await pickBuild();
  const base = `/wasm/${build}/spatil_web`;
  const mod = (await import(/* @vite-ignore */ `${base}.js`)) as Module;
  await mod.default({ module_or_path: `${base}_bg.wasm` });
  return { mod, build };
}
