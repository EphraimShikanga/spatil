// Chapter 8: Tidewater behind the panes. Its sky keeps the visitor's clock, its water reflects
// the panes, and the pointer sways the camera so the world moves as you look around.
import { STRIDE, type Landing } from './live';

const html = document.documentElement;
/** How far the pointer sways the camera at the screen's edge: across, up, and turning. */
const SWAY: [number, number, number] = [0.1, 0.04, 3];
const REFLECTION = 0.55;
const OPACITY = 16;
const VISIBLE = 18;

export function wireWorlds(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const els = l.els;
  const worlds = l.data.chapters.findIndex((c) => c.slug === 'worlds');
  if (worlds < 0) return;
  const own = els.map((el, i) => ({ el, i })).filter(({ el }) => Number(el.dataset.chapter) === worlds && ['feature', 'app'].includes(el.dataset.kind!));
  const here = () => l.track.current() === worlds && !l.track.overview;

  // ── reflections: each pane, mirrored in the water, as a faded copy ──
  const world = l.root.querySelector<HTMLElement>('[data-world]')!;
  const layer = document.createElement('div');
  layer.className = 'reflections';
  layer.setAttribute('aria-hidden', 'true');
  layer.inert = true;
  world.prepend(layer);
  signal.addEventListener('abort', () => layer.remove());
  const copies = own.map(({ el }) => {
    const copy = el.cloneNode(true) as HTMLElement;
    for (const node of [copy, ...copy.querySelectorAll<HTMLElement>('*')]) {
      node.removeAttribute('id');
      for (const a of [...node.attributes]) if (a.name.startsWith('data-') && !a.name.startsWith('data-astro')) node.removeAttribute(a.name);
    }
    copy.style.visibility = 'hidden';
    layer.append(copy);
    return copy;
  });
  const ids = Uint32Array.from(own.map(({ i }) => i));
  l.onFrame.push((a) => {
    const mix = s.world_mix();
    l.root.style.setProperty('--world-mix', mix.toFixed(3));
    if (mix <= 0.01) {
      for (const c of copies) c.style.visibility = 'hidden';
      return;
    }
    const m = s.mirrors(ids);
    own.forEach(({ i }, k) => {
      const c = copies[k];
      const show = m[k * 17 + 16] > 0 && a[i * STRIDE + VISIBLE] > 0;
      c.style.visibility = show ? 'visible' : 'hidden';
      if (!show) return;
      c.style.transform = `matrix3d(${m.subarray(k * 17, k * 17 + 16).join(',')})`;
      c.style.opacity = (a[i * STRIDE + OPACITY] * REFLECTION * mix).toFixed(3);
    });
  });

  // ── Tidewater shows while chapter 8 is in view ──
  const show = () => {
    s.set_tidewater(here());
    l.root.toggleAttribute('data-tidewater', here());
    l.schedule();
  };
  l.onChapter.push(show);

  // ── the pointer sways the camera, so the world moves as you look around ──
  let target: [number, number] = [0, 0];
  let swaying = 0;
  addEventListener(
    'pointermove',
    (e) => {
      if (!here() || html.dataset.motion === 'reduce' || s.replaying() || e.pointerType === 'touch') return;
      target = [(e.clientX / innerWidth) * 2 - 1, (e.clientY / innerHeight) * 2 - 1];
      if (swaying) return;
      swaying = requestAnimationFrame(() => {
        swaying = 0;
        const p = l.pose();
        p[0] += target[0] * SWAY[0];
        p[1] -= target[1] * SWAY[1];
        p[4] -= target[0] * SWAY[2];
        s.camera_goal(new Float32Array(p));
        l.schedule();
      });
    },
    { signal, passive: true },
  );
  show();
}
