// Chapter 11's own previews: a video that keeps the screen awake, and the lock screen's clock.
import type { Landing } from './live';

const html = document.documentElement;
const VIDEO_FPS = 24;
/** Where the video pane stands while it plays: over the front row, in the chapter's world units. */
const SCREENING: [number, number, number] = [0.44, 0.2, 0.06];
const DOTS = 6;
const GROW_MS = 620;
const EASE = 'cubic-bezier(0.22, 1, 0.36, 1)';
const reduced = () => html.dataset.motion === 'reduce';

export function wireLaptop(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const pane = (slug: string) => l.els.find((el) => el.dataset.slug === slug);
  const chip = (slug: string) => l.root.querySelector(`[data-preview-for="${slug}"]`);
  const orb = document.querySelector<HTMLElement>('button[data-orb]')!;
  const pressed = (slug: string, on: boolean, text: string) => {
    const b = pane(slug)?.querySelector<HTMLElement>('[data-try]');
    if (b) b.textContent = text;
    for (const el of [b, chip(slug)]) el?.setAttribute('aria-pressed', String(on));
  };

  // ── kept awake: while the video plays, the orb's rim lights and the page never dims ──
  const tip = l.root.querySelector<HTMLElement>('[data-kept]')!;
  const video = pane('kept-awake')?.querySelector<HTMLCanvasElement>('[data-video]');
  const awake = l.els.findIndex((el) => el.dataset.slug === 'kept-awake');
  let timer = 0;
  let frame = 0;
  const play = (on: boolean) => {
    clearInterval(timer);
    timer = 0;
    html.toggleAttribute('data-kept-awake', on);
    l.root.querySelector('[data-fps]')!.toggleAttribute('data-large', on);
    pane('kept-awake')!.toggleAttribute('data-playing', on);
    pressed('kept-awake', on, on ? 'Stop the video' : 'Play the video');
    if (on) l.awake.add('video');
    else l.awake.delete('video');
    tip.hidden = !on;
    if (on) s.stand(awake, ...SCREENING);
    else s.send_home(awake, false);
    l.schedule();
    if (!on) return;
    const r = orb.getBoundingClientRect();
    const right = r.left + r.width / 2 > innerWidth * 0.6;
    tip.style.left = right ? '' : `${r.right + 12}px`;
    tip.style.right = right ? `${innerWidth - r.left + 12}px` : '';
    tip.style.top = `${r.top + r.height / 2 - 13}px`;
    paint(video!, frame);
    if (reduced()) return;
    timer = window.setInterval(() => {
      if (document.hidden) return;
      paint(video!, ++frame);
      // Each frame of the video is a frame the world draws.
      l.schedule();
    }, 1000 / VIDEO_FPS);
  };
  if (video) {
    pane('kept-awake')!.querySelector('[data-try]')!.addEventListener('click', () => play(!html.hasAttribute('data-kept-awake')), { signal });
    l.onChapter.push(() => html.hasAttribute('data-kept-awake') && play(false));
  }

  // ── the lock: the orb grows to the middle over a world with empty windows, and shrinks back ──
  const lock = l.root.querySelector<HTMLElement>('[data-lock]')!;
  const face = lock.querySelector<HTMLElement>('[data-lock-face]')!;
  const dots = lock.querySelector<HTMLElement>('[data-lock-dots]')!;
  let timers: number[] = [];
  const later = (ms: number, f: () => void) => timers.push(window.setTimeout(f, ms));
  const travel = (back: boolean) => {
    const from = orb.getBoundingClientRect();
    const to = face.getBoundingClientRect();
    if (reduced() || !from.width) return;
    const small = {
      translate: `${from.left + from.width / 2 - to.left - to.width / 2}px ${from.top + from.height / 2 - to.top - to.height / 2}px`,
      scale: from.width / to.width,
    };
    const large = { translate: '0 0', scale: 1 };
    face.animate(back ? [large, small] : [small, large], { duration: GROW_MS, easing: EASE, fill: back ? 'forwards' : 'none' });
  };
  const unlock = () => {
    if (lock.hidden || lock.hasAttribute('data-leaving')) return;
    timers.forEach(clearTimeout);
    timers = [];
    lock.setAttribute('data-leaving', '');
    html.removeAttribute('data-locked');
    travel(true);
    later(reduced() ? 0 : GROW_MS, () => {
      lock.hidden = true;
      lock.removeAttribute('data-leaving');
      html.removeAttribute('data-lock-orb');
      for (const a of face.getAnimations()) a.cancel();
      pressed('spatil-lock', false, 'Try it');
    });
  };
  const begin = () => {
    if (!lock.hidden) return unlock();
    if (html.hasAttribute('data-kept-awake')) play(false);
    face.innerHTML = orb.innerHTML;
    const now = new Date();
    lock.querySelector('[data-lock-time]')!.textContent = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
    lock.querySelector('[data-lock-date]')!.textContent = now.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long' });
    dots.replaceChildren();
    lock.hidden = false;
    html.setAttribute('data-locked', '');
    html.setAttribute('data-lock-orb', '');
    pressed('spatil-lock', true, 'Stop');
    travel(false);
    for (let k = 0; k < DOTS; k++) later(1500 + k * 210, () => dots.append(document.createElement('i')));
    later(1500 + DOTS * 210 + 900, unlock);
  };
  pane('spatil-lock')?.querySelector('[data-try]')?.addEventListener('click', begin, { signal });
  lock.addEventListener('click', unlock, { signal });
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || lock.hidden) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    unlock();
  }, { signal, capture: true });
  l.onChapter.push(unlock);
  signal.addEventListener('abort', () => {
    clearInterval(timer);
    timers.forEach(clearTimeout);
    for (const a of ['data-kept-awake', 'data-locked', 'data-lock-orb']) html.removeAttribute(a);
  });
}

/** A small film of its own: a boat crossing at dusk. */
function paint(canvas: HTMLCanvasElement, frame: number): void {
  const [w, h] = [canvas.width, canvas.height];
  const g = canvas.getContext('2d')!;
  const t = frame / VIDEO_FPS;
  const sky = g.createLinearGradient(0, 0, 0, h * 0.62);
  sky.addColorStop(0, '#1b2338');
  sky.addColorStop(1, '#c2703d');
  g.fillStyle = sky;
  g.fillRect(0, 0, w, h * 0.62);
  g.fillStyle = '#f3c58a';
  g.beginPath();
  g.arc(w * 0.68, h * 0.5, h * 0.11, 0, Math.PI * 2);
  g.fill();
  g.fillStyle = '#16202e';
  g.fillRect(0, h * 0.62, w, h * 0.38);
  g.strokeStyle = 'rgba(243, 197, 138, 0.35)';
  g.lineWidth = 2;
  for (let k = 0; k < 6; k++) {
    const y = h * (0.67 + k * 0.055);
    const x = w * 0.68 + Math.sin(t * 1.7 + k * 1.3) * (6 + k * 3);
    g.beginPath();
    g.moveTo(x - 14 - k * 4, y);
    g.lineTo(x + 14 + k * 4, y);
    g.stroke();
  }
  const x = ((t * 22) % (w + 80)) - 40;
  const y = h * 0.66 + Math.sin(t * 2.1) * 2;
  g.fillStyle = '#0c1017';
  g.beginPath();
  g.moveTo(x - 22, y);
  g.lineTo(x + 22, y);
  g.lineTo(x + 14, y + 9);
  g.lineTo(x - 14, y + 9);
  g.fill();
  g.beginPath();
  g.moveTo(x, y - 2);
  g.lineTo(x, y - 38);
  g.lineTo(x + 18, y - 6);
  g.fill();
}
