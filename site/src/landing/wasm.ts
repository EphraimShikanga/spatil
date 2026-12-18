// Picks Spatil's wasm build for this browser and loads it: the one scene the landing and the docs map share.
import type { Module } from './live';

/** Floats per pane from `Spatil.panes()`. */
export const STRIDE = 20;

/** The GPU's name as WebGL reports it, which a faked user agent doesn't change. */
function gpuName(): string {
  try {
    const gl = document.createElement('canvas').getContext('webgl');
    const info = gl?.getExtension('WEBGL_debug_renderer_info');
    const name = info ? String(gl!.getParameter(info.UNMASKED_RENDERER_WEBGL)) : '';
    gl?.getExtension('WEBGL_lose_context')?.loseContext();
    return name;
  } catch {
    return '';
  }
}

/** Chromium on a Linux desktop: its WebGPU canvas hands Vulkan images too small for some canvas sizes, so the scene draws nothing. */
export function brokenWebGpu(ua = navigator.userAgent, gpu = gpuName, chromium = 'chrome' in window): boolean {
  if (!chromium || /CrOS|Windows|Macintosh/.test(ua)) return false;
  if (/Linux/.test(ua) && !/Android/.test(ua)) return true;
  // DevTools' device emulation fakes the user agent (Android or iPhone); the GPU still says what it is.
  const name = gpu();
  return /Mesa|Intel|AMD|Radeon|NVIDIA|GeForce|Quadro|llvmpipe|SwiftShader/i.test(name) && !/Direct3D|D3D11|Metal/i.test(name);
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
