// The docs map: each section a constellation of windows in Spatil's own scene, Strata or Aether as
// the orb says; the camera travels between them, and a page opens out of its window.
import type { Spatil } from '../landing/live';
import { loadSpatil, STRIDE } from '../landing/wasm';
import { navigate } from 'astro:transitions/client';

type Pose = [number, number, number, number, number, number, number];

const html = document.documentElement;
/** The landing's desk camera, CSS perspective 1500 px over a 900 px frame, with the horizon 290 px down to clear the intro. */
const TAN = 450 / 1500;
const SHIFT = 1 - (2 * 290) / 900;
const EYE_Y = 0.484;
const DIST = 1.5;
/** How long a window takes to grow into its page, or shrink back, ms. */
const SHEET_MS = 420;
const SHEET_EASE = 'cubic-bezier(0.32, 0, 0.18, 1)';
/** Scroll that travels one section, px, and how long before the next step. */
const WHEEL_STEP = 60;
const WHEEL_REST_MS = 450;
const OPACITY = 16;
const DEPTH = 17;
const VISIBLE = 18;

export const live = () => html.dataset.motion !== 'reduce' && innerWidth >= 1000 && innerHeight >= 640;

export class DocsMap {
  private readonly ac = new AbortController();
  private readonly els: HTMLElement[];
  private readonly canvas: HTMLCanvasElement;
  private readonly dimmer: HTMLElement;
  private readonly groups: { x: number; z: number; wide: number }[];
  private readonly stars: HTMLButtonElement[];
  private at = 0;
  private cover: HTMLElement | null = null;
  private readonly pos: [number, number, number][];
  private focusNext = -1;
  /** The page the camera has come up to, or -1 when it frames the whole constellation. */
  private framed = -1;
  private quiet = false;
  private s: Spatil | null = null;
  private raf = 0;
  private top = -1;

  constructor(private readonly root: HTMLElement) {
    this.els = [...root.querySelectorAll<HTMLElement>('[data-map-pane]')];
    this.canvas = root.querySelector('[data-map-canvas]')!;
    this.dimmer = root.querySelector('[data-map-dimmer]')!;
    const data = JSON.parse(root.querySelector('[data-map-layout]')!.textContent!);
    this.groups = data.groups;
    this.pos = data.panes.map((p: { pos: [number, number, number] }) => p.pos);
    // Back from a page: the page's sheet covers the map until it can shrink into its window.
    if (sessionStorage.getItem('spatil.docs-from')) this.cover = this.makeSheet();
    this.stars = [...root.querySelectorAll<HTMLButtonElement>('[data-fly]')];
    this.start(data.panes);
  }

  destroy(): void {
    this.ac.abort();
    cancelAnimationFrame(this.raf);
    this.s?.free();
    this.s = null;
    this.cover?.remove();
    delete html.dataset.map;
    for (const el of this.els) for (const k of ['transform', 'visibility', 'opacity', 'z-index'] as const) el.style.removeProperty(k);
    this.dimmer.hidden = true;
  }

  /** The camera that frames constellation `n`, its neighbours showing at the edges. */
  private pose(n = this.at): Pose {
    const g = this.groups[n];
    const fovy = (2 * Math.atan(TAN) * 180) / Math.PI;
    const d = Math.max(1.4, (g.wide * 0.68) / (TAN * (innerWidth / innerHeight)));
    return [g.x, (EYE_Y * d) / DIST, g.z + d - 0.1, 0, 0, SHIFT, fovy];
  }

  private fly(n: number, cut = false): void {
    const s = this.s;
    n = Math.max(0, Math.min(this.groups.length - 1, n));
    if (!s) return;
    this.at = n;
    sessionStorage.setItem('spatil.docs-at', String(n));
    if (s.presented() >= 0) s.dismiss();
    if (this.framed >= 0) s.unframe();
    this.framed = -1;
    this.root.removeAttribute('data-framed');
    const pose = new Float32Array(this.pose());
    if (cut) s.camera_cut(pose);
    else s.camera_goal(pose);
    this.stars.forEach((b, k) => b.setAttribute('aria-current', String(k === n)));
    this.schedule();
  }

  private size(): void {
    const dpr = Math.min(2, devicePixelRatio || 1);
    this.canvas.width = Math.round(innerWidth * dpr);
    this.canvas.height = Math.round(innerHeight * dpr);
  }

  private async start(panes: unknown[]): Promise<void> {
    let s: Spatil;
    try {
      const { mod, build } = await loadSpatil();
      if (this.ac.signal.aborted) return;
      this.size();
      this.at = this.startAt();
      const [x, y, z, pitch, yaw, shift, fovy] = this.pose();
      s = await mod.Spatil.start(this.canvas, build, JSON.stringify({ pose: { eye: [x, y, z], pitch, yaw, shift, fovy }, panes }), innerWidth, innerHeight);
    } catch (err) {
      console.info('Spatil: no live scene, the docs stay a list.', err);
      this.cover?.remove();
      return;
    }
    if (this.ac.signal.aborted) return s.free();
    this.s = s;
    const scene = () => s.set_aether(html.dataset.scene === 'aether');
    s.set_cut(true);
    s.set_reveal(1);
    scene();
    html.dataset.map = 'on';
    this.fly(this.at, true);
    this.comeBack();
    s.set_cut(false);
    this.schedule();

    const signal = this.ac.signal;
    const seen = new MutationObserver(() => {
      scene();
      this.schedule();
    });
    seen.observe(html, { attributes: true, attributeFilter: ['data-scene'] });
    signal.addEventListener('abort', () => seen.disconnect());
    addEventListener('resize', () => this.resize(), { signal, passive: true });
    this.root.addEventListener('click', (e) => this.open(e), { signal });
    addEventListener('keydown', (e) => this.key(e), { signal });
    this.root.addEventListener('focusin', (e) => this.focus(e), { signal });
    addEventListener('wheel', (e) => this.wheel(e), { signal, passive: true });
  }

  private startAt(): number {
    const from = sessionStorage.getItem('spatil.docs-from');
    const el = this.els.find((el) => el.getAttribute('href') === from);
    const n = el ? Number(el.dataset.group) : Number(sessionStorage.getItem('spatil.docs-at') ?? 0);
    return Math.max(0, Math.min(this.groups.length - 1, n || 0));
  }

  /** The pages of the constellation in view, in reading order. */
  private cards(): number[] {
    return this.els.map((el, i) => (el.classList.contains('pane') && Number(el.dataset.group) === this.at ? i : -1)).filter((i) => i >= 0);
  }

  /** Comes up to page `i` in the constellation in view; the keys stay inside it until Esc. */
  private visit(i: number): void {
    const s = this.s;
    if (!s || i < 0) return;
    this.framed = i;
    this.root.setAttribute('data-framed', '');
    s.frame_pane(i);
    // A page out of sight can't take focus until the scene has drawn it.
    this.focusNext = i;
    this.schedule();
  }

  private leave(): void {
    (document.activeElement as HTMLElement | null)?.blur();
    this.fly(this.at);
  }

  /** The page nearest the framed one in a direction, as the floor lies: across, and back is up. */
  private toward(dx: number, dy: number): number {
    const cards = this.cards();
    const [fx, , fz] = this.pos[this.framed];
    let best = -1;
    let score = Infinity;
    for (const i of cards) {
      if (i === this.framed) continue;
      const x = this.pos[i][0] - fx;
      const y = fz - this.pos[i][2];
      const along = x * dx + y * dy;
      if (along <= 0.01) continue;
      const off = Math.abs(x * dy - y * dx);
      if (along + off * 2 < score) [best, score] = [i, along + off * 2];
    }
    if (best >= 0) return best;
    // Nothing that way: wrap round to the furthest the other way.
    let far = -Infinity;
    for (const i of cards) {
      const along = (this.pos[i][0] - fx) * dx + (fz - this.pos[i][2]) * dy;
      if (-along > far) [best, far] = [i, -along];
    }
    return best === this.framed ? -1 : best;
  }

  /** Tab lands on a page from outside: come up to it. */
  private focus(e: FocusEvent): void {
    const el = (e.target as HTMLElement).closest<HTMLElement>('[data-map-pane]');
    // A click focuses too; framing then would slide the page out from under the pointer.
    if (!el || !this.s || this.quiet || !el.matches(':focus-visible')) return;
    const i = this.els.indexOf(el);
    if (i === this.framed) return;
    const n = Number(el.dataset.group);
    if (n !== this.at) {
      this.at = n;
      sessionStorage.setItem('spatil.docs-at', String(n));
      this.stars.forEach((b, k) => b.setAttribute('aria-current', String(k === n)));
    }
    this.visit(i);
  }

  private key(e: KeyboardEvent): void {
    const t = e.target as HTMLElement;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || t.closest('input, textarea, [contenteditable], dialog')) return;
    const cards = this.cards();
    if (this.framed >= 0) {
      const k = cards.indexOf(this.framed);
      const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
      if (dir) {
        e.preventDefault();
        this.visit(this.toward(dir[0], dir[1]));
      } else if (e.key === 'Tab') {
        e.preventDefault();
        this.visit(cards[(k + (e.shiftKey ? -1 : 1) + cards.length) % cards.length]);
      } else if (e.key === 'Enter' && document.activeElement !== this.els[this.framed]) {
        e.preventDefault();
        this.els[this.framed].click();
      } else if (e.key === 'Escape') {
        e.preventDefault();
        this.leave();
      }
      return;
    }
    if ((e.key === 'ArrowDown' || e.key === 'Enter' || (e.key === 'Tab' && !e.shiftKey)) && !t.closest('a, button, input')) {
      e.preventDefault();
      this.visit(cards[0]);
      return;
    }
    const step = { ArrowLeft: -1, ArrowRight: 1, Home: -Infinity, End: Infinity }[e.key];
    if (step === undefined) return;
    e.preventDefault();
    this.fly(Number.isFinite(step) ? this.at + step : step < 0 ? 0 : this.groups.length - 1);
  }

  private wheeled = 0;
  private wheelAt = 0;
  private wheel(e: WheelEvent): void {
    if ((e.target as HTMLElement).closest('dialog, .menu, [role=dialog]')) return;
    const now = performance.now();
    if (now - this.wheelAt < WHEEL_REST_MS) return;
    this.wheeled += Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    if (Math.abs(this.wheeled) < WHEEL_STEP) return;
    const step = Math.sign(this.wheeled);
    this.wheeled = 0;
    this.wheelAt = now;
    if (this.framed >= 0) {
      const cards = this.cards();
      this.visit(cards[(cards.indexOf(this.framed) + step + cards.length) % cards.length]);
    } else if (this.groups[this.at + step]) this.fly(this.at + step);
  }

  private makeSheet(): HTMLElement {
    const el = document.createElement('div');
    el.className = 'sheet';
    el.style.cssText = `position:fixed;overflow:hidden;color:inherit;left:0;top:0;width:100vw;height:100vh;z-index:2;pointer-events:none;background:${pageColour()}`;
    this.root.append(el);
    return el;
  }

  private static box(r: DOMRect, radius: number) {
    return { left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px`, borderRadius: `${radius}px` };
  }

  /** Back from a page: its sheet shrinks into the page's window. */
  private comeBack(): void {
    const from = sessionStorage.getItem('spatil.docs-from');
    sessionStorage.removeItem('spatil.docs-from');
    const sheet = this.cover;
    this.cover = null;
    const el = this.els.find((el) => el.getAttribute('href') === from);
    if (!sheet) return;
    if (!el) return sheet.remove();
    requestAnimationFrame(() => {
      const full = DocsMap.box(new DOMRect(0, 0, innerWidth, innerHeight), 0);
      const pane = DocsMap.box(el.getBoundingClientRect(), 10);
      const card = { background: cardColour(), boxShadow: `inset 0 0 0 1px ${HAIR}` };
      const run = sheet.animate([{ ...full, background: sheet.style.background }, { ...full, ...card, offset: 0.3 }, { ...pane, ...card, opacity: 1, offset: 0.85 }, { ...pane, ...card, opacity: 0 }], { duration: SHEET_MS * 1.3, easing: SHEET_EASE, fill: 'forwards' });
      run.onfinish = () => {
        sheet.remove();
        this.quiet = true;
        el.focus({ preventScroll: true });
        this.quiet = false;
      };
    });
  }

  private open(e: MouseEvent): void {
    const star = (e.target as HTMLElement).closest<HTMLElement>('[data-fly]');
    if (star) return this.fly(Number(star.dataset.fly));
    const hit = (e.target as HTMLElement).closest<HTMLElement>('[data-map-pane]');
    const s = this.s;
    if (!hit || !s || e.ctrlKey || e.metaKey || e.shiftKey || e.button) return;
    // A page in another constellation: travel there first.
    const n = Number(hit.dataset.group);
    if (n !== this.at) {
      e.preventDefault();
      return this.fly(n);
    }
    if (!(hit instanceof HTMLAnchorElement)) return;
    e.preventDefault();
    const a = hit;
    // The window grows into the page: a sheet from its box to the whole screen, then the page on it.
    const sheet = this.makeSheet();
    const page = sheet.style.background;
    const full = DocsMap.box(new DOMRect(0, 0, innerWidth, innerHeight), 0);
    const pane = DocsMap.box(a.getBoundingClientRect(), 10);
    const card = { background: cardColour(), boxShadow: `inset 0 0 0 1px ${HAIR}` };
    const title = a.querySelector('b')!.cloneNode(true) as HTMLElement;
    title.style.cssText = 'position:absolute;left:16px;top:14px;font-size:15px;font-weight:500;white-space:nowrap';
    sheet.append(title);
    title.animate([{ opacity: 1 }, { opacity: 0 }], { duration: SHEET_MS * 0.5, fill: 'forwards' });
    a.style.visibility = 'hidden';
    const run = sheet.animate([{ ...pane, ...card }, { ...full, ...card, offset: 0.7 }, { ...full, background: page, boxShadow: 'none' }], { duration: SHEET_MS, easing: SHEET_EASE, fill: 'forwards' });
    run.onfinish = () => navigate(a.href);
  }

  private resize(): void {
    const s = this.s;
    if (!s) return;
    if (!live()) return this.destroy();
    this.size();
    s.resize(this.canvas.width, this.canvas.height, innerWidth, innerHeight);
    s.camera_cut(new Float32Array(this.pose()));
    this.schedule();
  }

  private schedule(): void {
    if (!this.raf && this.s && !document.hidden) this.raf = requestAnimationFrame((now) => this.frame(now));
  }

  private frame(now: number): void {
    this.raf = 0;
    const s = this.s;
    if (!s) return;
    const moving = s.frame(now);
    const a = s.panes();
    const top = s.presented();
    if (top !== this.top) {
      this.els[this.top]?.classList.remove('presented');
      this.els[top]?.classList.add('presented');
      this.top = top;
    }
    this.els.forEach((el, i) => {
      const o = i * STRIDE;
      const show = a[o + VISIBLE] > 0 && a[o + OPACITY] > 0.004;
      el.style.visibility = show ? 'visible' : 'hidden';
      if (!show) return;
      el.style.transform = `matrix3d(${a.subarray(o, o + 16).join(',')})`;
      el.style.opacity = a[o + OPACITY] >= 0.999 ? '' : a[o + OPACITY].toFixed(3);
      el.style.zIndex = String(i === top ? 99999 : Math.max(1, Math.round(60000 - a[o + DEPTH] * 600)));
    });
    if (this.focusNext >= 0 && this.els[this.focusNext].style.visibility === 'visible') {
      this.quiet = true;
      this.els[this.focusNext].focus({ preventScroll: true });
      this.quiet = false;
      this.focusNext = -1;
    }
    const dim = s.dim();
    this.dimmer.hidden = dim <= 0.001;
    this.dimmer.style.opacity = dim.toFixed(3);
    if (moving) this.schedule();
  }
}

const HAIR = 'rgba(255, 255, 255, 0.1)';

/** A window's colour, opaque, so the sheet hides what is behind it as it grows. */
function cardColour(): string {
  return getComputedStyle(html).getPropertyValue('--s2').trim() || '#1b1d22';
}

/** The page's own colour, wherever the stylesheet put it. */
function pageColour(): string {
  for (const el of [document.body, html]) {
    const c = getComputedStyle(el).backgroundColor;
    if (c && c !== 'transparent' && !/rgba\(.*,\s*0\)$/.test(c)) return c;
  }
  return '#0b0c0e';
}

let map: DocsMap | null = null;
document.addEventListener('astro:page-load', () => {
  map?.destroy();
  const root = document.querySelector<HTMLElement>('[data-map]');
  map = root && live() ? new DocsMap(root) : null;
});
document.addEventListener('astro:before-swap', () => {
  map?.destroy();
  map = null;
});
