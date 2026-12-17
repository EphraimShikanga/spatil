// Chapter 10: two monitors onto one world, drawn twice: through the glass, and from above. Windows
// are dragged across the gap, and a monitor can be unplugged.
import type { Landing } from './live';

export interface ScreensView {
  frame(now: number): boolean;
  places(): Float32Array;
  from_above(): Float32Array;
  grab(i: number, x: number, y: number): void;
  drag(x: number, y: number): void;
  release(): void;
  set_plugged(monitor: number, on: boolean): void;
  set_cut(cut: boolean): void;
  free(): void;
}
export interface ScreensModule {
  new (): ScreensView;
  floor(): Float32Array;
  eye(): Float32Array;
}

const html = document.documentElement;
/** The desk's corner on the 1440 × 900 frame. */
const DESK: [number, number] = [640, 130];
/** The view from above: where the glass is drawn, and px down per px of depth. */
const GLASS_Y = 128;
const DEEP = 0.115;

export function wireScreens(l: Landing): void {
  const signal = l.ac.signal;
  const root = l.root.querySelector<HTMLElement>('[data-screens]')!;
  const desk = root.querySelector<HTMLElement>('[data-desk]')!;
  const monitors = [...root.querySelectorAll<HTMLElement>('[data-monitor]')];
  const windows = monitors.flatMap((m) => [...m.querySelectorAll<HTMLElement>('[data-window]')]);
  const marks = [...root.querySelectorAll<SVGGElement>('[data-above]')];
  const Screens = l.mod!.ScreensView;
  const view = new Screens();
  let raf = 0;

  // ── what stands still: the floor on each monitor, and what each one sees, from above ──
  const floor = Screens.floor();
  for (const m of monitors) {
    const canvas = m.querySelector('canvas')!;
    const g = canvas.getContext('2d')!;
    g.scale(canvas.width / m.offsetWidth, canvas.height / m.offsetHeight);
    g.translate(-DESK[0] - m.offsetLeft, -DESK[1] - m.offsetTop);
    g.strokeStyle = 'rgba(160, 178, 205, 0.34)';
    g.lineWidth = 1;
    g.beginPath();
    for (let i = 0; i < floor.length; i += 4) {
      g.moveTo(floor[i], floor[i + 1]);
      g.lineTo(floor[i + 2], floor[i + 3]);
    }
    g.stroke();
  }
  const [eyeX, eyeDepth, ...edges] = Screens.eye();
  const eye = [eyeX - DESK[0], GLASS_Y + eyeDepth * DEEP];
  root.querySelectorAll<SVGPolygonElement>('[data-sees]').forEach((el, m) => {
    const far = (x: number) => {
      const t = (eye[1] + 10) / (eye[1] - GLASS_Y);
      return `${eye[0] + (x - DESK[0] - eye[0]) * t},-10`;
    };
    const [a, b] = [edges[m * 2], edges[m * 2 + 1]];
    el.setAttribute('points', `${eye[0]},${eye[1]} ${far(a)} ${far(b)}`);
  });
  root.querySelector('[data-eye]')!.setAttribute('transform', `translate(${eye[0]} ${eye[1]})`);

  const paint = () => {
    const at = view.places();
    windows.forEach((el, k) => (el.style.transform = `translate(${at[k * 3]}px, ${at[k * 3 + 1]}px) scale(${at[k * 3 + 2]})`));
    const above = view.from_above();
    marks.forEach((g, i) => {
      const [x1, x2, z] = above.subarray(i * 3, i * 3 + 3);
      g.setAttribute('transform', `translate(${x1 - DESK[0]} ${GLASS_Y + z * DEEP})`);
      g.querySelector('rect')!.setAttribute('width', String(x2 - x1));
      g.querySelector('text')!.setAttribute('x', String((x2 - x1) / 2));
    });
  };
  const draw = (now: number) => {
    raf = 0;
    const moving = view.frame(now);
    paint();
    if (moving) kick();
  };
  const kick = () => (raf ||= requestAnimationFrame(draw));
  paint();

  /** A pointer on the 1440 × 900 frame the desk is laid out on. */
  const frame = (e: PointerEvent): [number, number] => {
    const r = desk.getBoundingClientRect();
    const k = r.width / desk.offsetWidth;
    return [DESK[0] + (e.clientX - r.left) / k, DESK[1] + (e.clientY - r.top) / k];
  };
  const cut = () => view.set_cut(html.dataset.motion === 'reduce');
  let held = -1;
  desk.addEventListener('pointerdown', (e) => {
    const el = (e.target as Element).closest<HTMLElement>('[data-window]');
    if (!el || e.button !== 0) return;
    held = e.pointerId;
    desk.setPointerCapture(held);
    desk.toggleAttribute('data-held', true);
    cut();
    view.grab(Number(el.dataset.window), ...frame(e));
    kick();
  }, { signal });
  desk.addEventListener('pointermove', (e) => {
    if (e.pointerId !== held) return;
    view.drag(...frame(e));
    kick();
  }, { signal, passive: true });
  const drop = (e: PointerEvent) => {
    if (e.pointerId !== held) return;
    held = -1;
    desk.removeAttribute('data-held');
    view.release();
    kick();
  };
  desk.addEventListener('pointerup', drop, { signal });
  desk.addEventListener('pointercancel', drop, { signal });

  // ── pulling a plug; the last monitor can't be ──
  const plugs = [...root.querySelectorAll<HTMLButtonElement>('[data-plug]')];
  const plug = (m: number, on: boolean) => {
    cut();
    view.set_plugged(m, on);
    root.toggleAttribute(`data-off-${m}`, !on);
    plugs[m].textContent = on ? 'Unplug' : 'Plug in';
    plugs[1 - m].disabled = !on;
    kick();
  };
  plugs.forEach((b, m) => b.addEventListener('click', () => plug(m, root.hasAttribute(`data-off-${m}`)), { signal }));
  l.onChapter.push(() => plugs.forEach((_, m) => root.hasAttribute(`data-off-${m}`) && plug(m, true)));

  signal.addEventListener('abort', () => {
    cancelAnimationFrame(raf);
    view.free();
  });
}
