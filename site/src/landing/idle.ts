// When nobody is looking: the world dims and eases back, then the cursor flies onto the orb as
// its second hand, as Spatil's own does. And chapter 11's frame counter.
import type { Landing } from './live';
import { toast } from './memory';

const html = document.documentElement;
const DIM_AFTER_MS = 60_000;
const FLY_AFTER_MS = 75_000;
/** How far the camera eases back when the world dims: the lens widens by this much. */
const EASE_BACK = 1.04;
/** The face's radius over half the orb's box, as the design draws it. */
const FACE = 28 / 30;

export function wireIdle(l: Landing): void {
  const s = l.spatil!;
  const m = l.mod!;
  const signal = l.ac.signal;
  const pill = l.root.querySelector<HTMLElement>('[data-idle-pill]')!;
  const cursor = l.root.querySelector<HTMLElement>('[data-fake-cursor]')!;
  const reduced = () => html.dataset.motion === 'reduce';
  let last = performance.now();
  let grace = 0;
  let state: 'awake' | 'dim' | 'fly' = 'awake';
  let pointer: [number, number] = [innerWidth / 2, innerHeight / 2];
  let ambient = 0;
  let velocity = 0;
  let goal = 0;
  let raf = 0;
  let before = 0;

  const hands = () => document.querySelectorAll<SVGElement>('button[data-orb] [data-hand="second"]');
  const fly = (now: number) => {
    const dt = before ? now - before : 16;
    before = now;
    [ambient, velocity] = s.ambient_step(ambient, velocity, goal, dt);
    const orb = document.querySelector('button[data-orb]')?.getBoundingClientRect();
    const resting = goal === 0 && ambient < 0.002 && Math.abs(velocity) < 0.01;
    if (!orb || resting) {
      raf = 0;
      before = 0;
      ambient = 0;
      velocity = 0;
      cursor.hidden = true;
      html.removeAttribute('data-idle-cursor');
      for (const h of hands()) h.setAttribute('opacity', '0');
      return;
    }
    const secs = (Date.now() / 1000) % 60;
    const angle = (secs / 60) * Math.PI * 2;
    const [x, y, alpha, turn, shrink, hand, hide] = m.idle_flight(ambient, pointer[0], pointer[1], orb.left + orb.width / 2, orb.top + orb.height / 2, (orb.width / 2) * FACE, angle);
    cursor.hidden = hide === 0;
    cursor.style.opacity = alpha.toFixed(3);
    cursor.style.transform = `translate(${x - 5}px, ${y - 3}px) rotate(${turn}rad) scale(${shrink})`;
    html.toggleAttribute('data-idle-cursor', hide > 0);
    for (const h of hands()) {
      h.setAttribute('opacity', hand.toFixed(3));
      h.setAttribute('transform', `rotate(${(angle * 180) / Math.PI})`);
    }
    raf = requestAnimationFrame(fly);
  };
  const flight = (to: number) => {
    // In its own chapters Familiar flies the cursor itself.
    l.familiar?.setIdle(to === 1);
    if (to === 1 && l.familiar?.shown) return;
    goal = to;
    if (!raf) raf = requestAnimationFrame(fly);
  };

  const dim = () => {
    state = 'dim';
    html.dataset.idle = '';
    pill.hidden = false;
    if (!reduced() && !s.replaying()) {
      const pose = l.pose();
      pose[6] *= EASE_BACK;
      s.camera_goal(new Float32Array(pose));
      l.schedule();
    }
  };
  const wake = () => {
    last = performance.now();
    if (state === 'awake') return;
    state = 'awake';
    delete html.dataset.idle;
    pill.hidden = true;
    flight(0);
    l.update(false);
  };
  const input = (e: Event) => {
    if (e instanceof PointerEvent) pointer = [e.clientX, e.clientY];
    if (performance.now() < grace) return;
    wake();
  };
  for (const t of ['pointermove', 'pointerdown', 'keydown', 'wheel', 'touchstart', 'scroll']) addEventListener(t, input, { signal, passive: true, capture: true });
  const timer = window.setInterval(() => {
    if (document.hidden) return;
    if (l.awake.size) {
      last = performance.now();
      return;
    }
    const idle = performance.now() - last;
    if (state === 'awake' && idle >= DIM_AFTER_MS) dim();
    if (state === 'dim' && idle >= FLY_AFTER_MS && !reduced()) {
      state = 'fly';
      flight(1);
    }
  }, 500);
  signal.addEventListener('abort', () => {
    clearInterval(timer);
    cancelAnimationFrame(raf);
  });

  // The idle pane skips the wait: dim now, and fly a few seconds later.
  const tryIdle = l.els.find((el) => el.dataset.slug === 'idle')?.querySelector<HTMLButtonElement>('[data-try]');
  tryIdle?.addEventListener(
    'click',
    () => {
      grace = performance.now() + 900;
      last = performance.now() - (FLY_AFTER_MS - 4000);
      dim();
      toast(l, 'Now keep still…');
    },
    { signal },
  );

  // ── render on demand: chapter 11 counts the frames the page actually draws ──
  const laptop = Number(l.els.find((el) => el.dataset.slug === 'render-on-demand')?.dataset.chapter ?? -1);
  const fps = l.root.querySelector<HTMLElement>('[data-fps]')!;
  const n = fps.querySelector<HTMLElement>('[data-fps-n]')!;
  const frames: number[] = [];
  l.onFrame.push((_, now) => frames.push(now));
  let counting = 0;
  const count = () => {
    const now = performance.now();
    while (frames.length && frames[0] < now - 1000) frames.shift();
    n.textContent = String(frames.length);
  };
  const watch = (k: number) => {
    clearInterval(counting);
    fps.hidden = k !== laptop;
    if (k !== laptop) return;
    count();
    counting = window.setInterval(count, 200);
  };
  l.onChapter.push(watch);
  watch(l.track.current());
  signal.addEventListener('abort', () => clearInterval(counting));
}
