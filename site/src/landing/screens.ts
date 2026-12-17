// Chapter 10: two monitors, each with its own camera, looking into one world. A window dragged
// across the gap leaves one and enters the other.
import type { Landing } from './live';

export interface ScreensView {
  frame(now: number): boolean;
  places(): Float32Array;
  grab(i: number, x: number, y: number): void;
  drag(x: number, y: number): void;
  release(): void;
  set_cut(cut: boolean): void;
  free(): void;
}

const html = document.documentElement;

export function wireScreens(l: Landing): void {
  const signal = l.ac.signal;
  const root = l.root.querySelector<HTMLElement>('[data-screens]')!;
  const desk = root.querySelector<HTMLElement>('[data-desk]')!;
  const panes = [...root.querySelectorAll<HTMLElement>('[data-monitor] > [data-window]')];
  const view = new l.mod!.ScreensView();
  let raf = 0;

  const paint = () => {
    const at = view.places();
    panes.forEach((el, k) => (el.style.transform = `translate(${at[k * 3]}px, ${at[k * 3 + 1]}px) scale(${at[k * 3 + 2]})`));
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
    return [690 + (e.clientX - r.left) / k, 150 + (e.clientY - r.top) / k];
  };
  let held = -1;
  desk.addEventListener('pointerdown', (e) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-window]');
    if (!el || e.button !== 0) return;
    held = e.pointerId;
    desk.setPointerCapture(held);
    desk.toggleAttribute('data-held', true);
    view.set_cut(html.dataset.motion === 'reduce');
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
  signal.addEventListener('abort', () => {
    cancelAnimationFrame(raf);
    view.free();
  });
}
