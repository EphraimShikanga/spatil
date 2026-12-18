// The Atlas and the roadmap: every feature a tile in Spatil's scene. The roadmap is the same world seen from the side, so moving between them turns the camera and regroups the tiles.
import type { Spatil } from '../landing/live';
import { loadSpatil, STRIDE } from '../landing/wasm';

type Pose = [number, number, number, number, number, number, number];
type Spot = [number, number, number];
type View = 'atlas' | 'roadmap';

interface Layout {
  view: View;
  panes: unknown[];
  element: [number, number];
  atlas: Spot[];
  roadmap: Spot[];
  columns: { x: number; slug: string }[];
  /** How far back each status's first row stands. */
  starts: number[];
  /** Where each deck of the roadmap's road begins, along -z. */
  decks: number[];
  /** How long the roadmap's road is, from Now's first tile to the last idea. */
  road: number;
  side: number;
  column: number[];
  rank: number[];
  deck: number[];
  anchors: string[];
  tiles: number;
}

const html = document.documentElement;
/** The desk camera: CSS perspective 1500 px over a 900 px frame. */
const TAN = 450 / 1500;
const FOVY = (2 * Math.atan(TAN) * 180) / Math.PI;
/** The horizon this far down the 900 px frame, as in the design. */
const SHIFT = 1 - (2 * 370) / 900;
/** Eye height per unit of distance, so the front row stands near the screen's foot. */
const RISE = 0.24;
const OPACITY = 16;
const DEPTH = 17;
const VISIBLE = 18;
/** How far the fog reaches in each view: the Atlas's rows run far deeper than the landing's. */
const FOG = { atlas: 4, roadmap: 2.2 };
const WHEEL_STEP = 60;
const WHEEL_REST_MS = 450;

export const live = () => html.dataset.motion !== 'reduce' && innerWidth >= 1000 && innerHeight >= 640;

const rad = (d: number) => (d * Math.PI) / 180;

class AtlasScene {
  readonly ac = new AbortController();
  readonly root: HTMLElement;
  private readonly data: Layout;
  private readonly els: HTMLElement[];
  private readonly canvas: HTMLCanvasElement;
  private readonly dimmer: HTMLElement;
  private readonly says: HTMLElement;
  view: View;
  private s: Spatil | null = null;
  private raf = 0;
  private top = -1;
  /** How far the camera has walked in: a status on the Atlas, a deck on the roadmap. What it has passed fades. */
  private stop = 0;
  /** The Atlas's chapter the camera has come up to, or -1 for the whole field. */
  private at = -1;
  /** The tile the keys are on, or -1. */
  private on = -1;
  private hovered = -1;
  private only = '';
  private wheeled = 0;
  private wheelAt = 0;

  constructor(root: HTMLElement, view: View) {
    this.root = root;
    this.view = view;
    this.data = JSON.parse(root.querySelector('[data-atlas-layout]')!.textContent!);
    this.els = [...root.querySelectorAll<HTMLElement>('[data-atlas-pane]')];
    this.canvas = root.querySelector('[data-atlas-canvas]')!;
    this.dimmer = root.querySelector('[data-atlas-dimmer]')!;
    this.says = root.querySelector('[data-atlas-says]')!;
    this.stop = this.first();
    this.start();
  }

  destroy(): void {
    this.ac.abort();
    cancelAnimationFrame(this.raf);
    this.s?.free();
    this.s = null;
    delete html.dataset.atlas;
  }

  private size(): void {
    const dpr = Math.min(2, devicePixelRatio || 1);
    this.canvas.width = Math.round(innerWidth * dpr);
    this.canvas.height = Math.round(innerHeight * dpr);
  }

  private async start(): Promise<void> {
    let s: Spatil;
    try {
      const { mod, build } = await loadSpatil();
      if (this.ac.signal.aborted) return;
      this.size();
      const [x, y, z, pitch, yaw, shift, fovy] = this.pose();
      s = await mod.Spatil.start(this.canvas, build, JSON.stringify({ pose: { eye: [x, y, z], pitch, yaw, shift, fovy }, panes: this.data.panes }), innerWidth, innerHeight);
    } catch (err) {
      console.info('Spatil: no live scene, the Atlas stays a list.', err);
      return;
    }
    if (this.ac.signal.aborted) return s.free();
    this.s = s;
    const [ew, eh] = this.data.element;
    for (let i = 0; i < this.data.tiles; i++) s.set_element_size(i, ew, eh);
    s.set_cut(true);
    s.set_fog_reach(FOG[this.view]);
    // The landing's float is twice a tile's height here; a third of it keeps rows and labels together.
    s.set_aether_lift(0.3);
    s.set_reveal(1);
    s.set_aether(html.dataset.scene === 'aether');
    s.set_cut(false);
    html.dataset.atlas = 'on';
    this.arrive();
    this.schedule();

    const signal = this.ac.signal;
    const seen = new MutationObserver(() => {
      s.set_aether(html.dataset.scene === 'aether');
      this.schedule();
    });
    seen.observe(html, { attributes: true, attributeFilter: ['data-scene'] });
    signal.addEventListener('abort', () => seen.disconnect());
    addEventListener('resize', () => this.resize(), { signal, passive: true });
    addEventListener('keydown', (e) => this.key(e), { signal });
    addEventListener('wheel', (e) => this.wheel(e), { signal, passive: true });
    this.root.addEventListener('click', (e) => this.click(e), { signal });
    this.root.addEventListener('pointerover', (e) => this.hover(e), { signal });
    this.root.addEventListener('pointerout', (e) => {
      if ((e.target as HTMLElement).closest('.tile') && !(e.relatedTarget as HTMLElement | null)?.closest?.('.tile')) this.hover(null);
    }, { signal });
    this.root.addEventListener('focusin', (e) => {
      const el = (e.target as HTMLElement).closest<HTMLElement>('.tile');
      if (el?.matches(':focus-visible')) this.choose(this.els.indexOf(el));
    }, { signal });
  }

  // ── where things stand ──

  /** The camera: for the whole field at the stop walked to, a chapter there, or the chosen tile. */
  private pose(): Pose {
    const aspect = innerWidth / innerHeight;
    const spot = this.on >= 0 ? this.spots()[this.on] : null;
    if (this.view === 'atlas') {
      const cols = this.data.columns;
      const z0 = this.data.starts[this.stop];
      if (spot) return [spot[0], RISE * 1.6 + 0.12, spot[2] + 1.6, 0, 0, SHIFT, FOVY];
      if (this.at >= 0) return [cols[this.at].x, RISE * 1.6 + 0.12, z0 + 1.6, 0, 0, SHIFT, FOVY];
      const span = cols[cols.length - 1].x - cols[0].x + 0.4;
      const d = (span * 0.5) / (TAN * aspect);
      return [0, RISE * d, z0 + d, 0, 0, SHIFT, FOVY];
    }
    // From the side: the camera stands back along its turned forward from a point on the road, so
    // the deck walked to stands at the front left and the road runs off to the right.
    const side = this.data.side;
    const fx = -Math.sin(rad(side));
    const fz = -Math.cos(rad(side));
    const [[cx, cz], d, rise] = spot
      ? [[spot[0], spot[2]] as [number, number], 1.1, 0.12]
      : this.stop < 0
        ? this.whole(aspect)
        : [[-0.22 * Math.cos(rad(side)), this.data.decks[this.stop] - 0.8 + 0.22 * Math.sin(rad(side))] as [number, number], 2.3 / Math.min(1, aspect / 1.6), 0.16];
    return [cx - fx * d, rise * d, cz - fz * d, 0, side, SHIFT, FOVY];
  }

  private spots(): Spot[] {
    return this.view === 'atlas' ? this.data.atlas : this.data.roadmap;
  }

  /** How many stops the walk has: the Atlas's statuses, or the roadmap's decks. */
  /** The whole road, from its near end at the left edge to its far end at the right: where on it
   * the camera looks and from how far, solved from where both ends land across the screen. */
  private whole(aspect: number): [[number, number], number, number] {
    const [a, b] = [Math.sin(rad(this.data.side)), Math.cos(rad(this.data.side))];
    const k = TAN * aspect;
    const [left, right] = [0.86 * k, 0.84 * k];
    const near = left / (a + left * b);
    const d = this.data.road / (near + right / (a - right * b));
    return [[0, -near * d], d, 0.16];
  }

  /** Where the walk starts: the Atlas at its front row, the roadmap at the whole road. */
  private first(): number {
    return this.view === 'atlas' ? 0 : -1;
  }

  private stops(): number {
    return this.view === 'atlas' ? this.data.starts.length : this.data.decks.length;
  }

  /** Shows what's in front of the walk and fades what it has passed, and brings the Atlas's chapter names along. */
  private sync(): void {
    const s = this.s;
    if (!s) return;
    const passed = this.view === 'atlas' ? this.data.rank : this.data.deck;
    for (let i = 0; i < this.data.tiles; i++) {
      s.set_cleared(i, passed[i] < this.stop);
      s.set_hidden(i, !!this.only && this.els[i].dataset.chapter !== this.only);
    }
    const cols = this.data.columns.length;
    this.data.columns.forEach((c, n) => {
      const i = this.data.tiles + n;
      s.set_hidden(i, this.view !== 'atlas');
      if (this.view === 'atlas') s.stand(i, c.x, -0.075, this.data.starts[this.stop]);
    });
    this.data.decks.forEach((_, n) => {
      s.set_hidden(this.data.tiles + cols + n, this.view !== 'roadmap');
      s.set_cleared(this.data.tiles + cols + n, n < this.stop);
    });
  }

  /** Takes up what the address asks for: a chapter on the Atlas, a deck on the roadmap. */
  arrive(): void {
    const chapter = new URLSearchParams(location.search).get('chapter') ?? '';
    if (this.view === 'atlas' && this.data.columns.some((c) => c.slug === chapter)) this.filter(chapter);
    else if (this.view === 'roadmap') {
      const n = this.data.anchors.indexOf(location.hash.slice(1));
      if (n >= 0) this.walk(n);
    }
  }

  /** Moves every tile to this view's place, shows this view's labels, and turns the camera. */
  setView(view: View): void {
    const s = this.s;
    this.view = view;
    if (!s) return;
    if (s.presented() >= 0) s.dismiss();
    this.stop = this.first();
    this.at = -1;
    this.on = -1;
    this.only = '';
    s.set_fog_reach(FOG[view]);
    this.spots().forEach(([x, y, z], i) => s.stand(i, x, y, z));
    this.sync();
    this.hover(null);
    this.look();
    this.arrive();
  }

  private look(cut = false): void {
    const s = this.s;
    if (!s) return;
    const p = new Float32Array(this.pose());
    if (cut) s.camera_cut(p);
    else s.camera_goal(p);
    this.els.forEach((el) => el.classList.remove('chosen'));
    if (this.on >= 0) this.els[this.on].classList.add('chosen');
    this.schedule();
  }

  /** The tiles of an Atlas chapter, or of a roadmap deck, in the order they stand. */
  private members(n: number): number[] {
    const of = this.view === 'atlas' ? this.data.column : this.data.deck;
    const out: number[] = [];
    for (let i = 0; i < this.data.tiles; i++) if (of[i] === n && (!this.only || this.els[i].dataset.chapter === this.only)) out.push(i);
    return out;
  }

  /** The group the keys move between: the Atlas's chapter, or the roadmap's deck. */
  private group(): number {
    return this.view === 'atlas' ? this.at : Math.max(0, this.stop);
  }

  private settle(): void {
    this.hover(null);
    if (this.s && this.s.presented() >= 0) this.s.dismiss();
    this.sync();
    this.look();
  }

  /** Walks to a stop: the Atlas's status rows, or the roadmap's decks. */
  private walk(n: number): void {
    this.stop = Math.max(this.first(), Math.min(this.stops() - 1, n));
    this.on = -1;
    this.settle();
  }

  /** Comes up to an Atlas chapter. */
  private goTo(n: number): void {
    this.at = Math.max(0, Math.min(this.data.columns.length - 1, n));
    this.on = -1;
    this.settle();
  }

  /** The tile the keys stand on: the camera follows it, and its card shows beside it. */
  private choose(i: number): void {
    if (i < 0) return;
    if (this.view === 'atlas') {
      this.at = this.data.column[i];
      this.stop = this.data.rank[i];
    } else this.stop = this.data.deck[i];
    this.on = i;
    this.sync();
    this.look();
    requestAnimationFrame(() => setTimeout(() => this.hover(i), 380));
  }

  /** The tile nearest the chosen one in a direction: across, and further back is up. */
  private toward(dx: number, dy: number): number {
    const own = this.members(this.group());
    const [fx, fy, fz] = this.spots()[this.on];
    let best = -1;
    let score = Infinity;
    for (const i of own) {
      if (i === this.on) continue;
      const [x, y, z] = this.spots()[i];
      const a = x - fx;
      const b = y - fy + (fz - z);
      const along = a * dx + b * dy;
      if (along <= 0.005) continue;
      const off = Math.abs(a * dy - b * dx);
      if (along + off * 2 < score) [best, score] = [i, along + off * 2];
    }
    return best;
  }

  // ── input ──

  private key(e: KeyboardEvent): void {
    const t = e.target as HTMLElement;
    const s = this.s;
    if (!s || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || t.closest('input, textarea, select, [contenteditable], dialog, [data-atlas-pick]')) return;
    const k = e.key;
    const atlas = this.view === 'atlas';
    if (k === 'Escape') {
      if (s.presented() >= 0) s.dismiss();
      else if (this.on >= 0) this.on = -1;
      else if (this.at >= 0) this.at = -1;
      else if (this.stop > this.first()) this.stop = this.first();
      else return;
      e.preventDefault();
      this.settle();
      return;
    }
    if (k === 'PageDown' || k === 'PageUp') {
      e.preventDefault();
      this.walk(this.stop + (k === 'PageDown' ? 1 : -1));
      return;
    }
    if (this.on >= 0) {
      const own = this.members(this.group());
      const dir = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[k];
      if (dir) {
        e.preventDefault();
        const next = this.toward(dir[0], dir[1]);
        if (next >= 0) this.choose(next);
        else if (dir[0] && atlas) this.goTo(this.at + dir[0]);
        else if (dir[0]) this.walk(this.stop + dir[0]);
      } else if (k === 'Tab') {
        e.preventDefault();
        const at = own.indexOf(this.on);
        this.choose(own[(at + (e.shiftKey ? -1 : 1) + own.length) % own.length]);
      } else if (k === 'Enter') {
        e.preventDefault();
        if (s.presented() === this.on) this.els[this.on].click();
        else this.present(this.on);
      }
      return;
    }
    const inside = (k === 'ArrowDown' || k === 'Enter' || (k === 'Tab' && !e.shiftKey)) && !t.closest('a, button');
    if (k === 'ArrowLeft' || k === 'ArrowRight') {
      e.preventDefault();
      const step = k === 'ArrowLeft' ? -1 : 1;
      if (!atlas) this.walk(this.stop + step);
      else this.goTo(this.at < 0 ? (step < 0 ? this.data.columns.length - 1 : 0) : this.at + step);
    } else if (inside && (!atlas || this.at >= 0)) {
      e.preventDefault();
      // Inside a chapter, the first tile still ahead of the walk.
      const own = this.members(this.group());
      this.choose(own.find((i) => !atlas || this.data.rank[i] >= this.stop) ?? own[0]);
    } else if (atlas && (k === 'ArrowUp' || k === 'ArrowDown')) {
      e.preventDefault();
      this.walk(this.stop + (k === 'ArrowUp' ? 1 : -1));
    }
  }

  /** The wheel walks: on through the statuses or the decks. Sideways, it moves between the Atlas's chapters. */
  private wheel(e: WheelEvent): void {
    if ((e.target as HTMLElement).closest('dialog, .menu, [role=dialog], .card, [data-atlas-pick]')) return;
    const now = performance.now();
    if (now - this.wheelAt < WHEEL_REST_MS) return;
    const across = Math.abs(e.deltaX) > Math.abs(e.deltaY);
    this.wheeled += across ? e.deltaX : e.deltaY;
    if (Math.abs(this.wheeled) < WHEEL_STEP) return;
    const step = Math.sign(this.wheeled);
    this.wheeled = 0;
    this.wheelAt = now;
    if (across && this.view === 'atlas') this.goTo(this.at < 0 ? (step > 0 ? 0 : this.data.columns.length - 1) : this.at + step);
    else this.walk(this.stop + step);
  }

  private click(e: MouseEvent): void {
    const s = this.s;
    if (!s || e.ctrlKey || e.metaKey || e.shiftKey || e.button) return;
    const tile = (e.target as HTMLElement).closest<HTMLElement>('.tile');
    const i = tile ? this.els.indexOf(tile) : -1;
    if (i >= 0 && s.presented() === i) return;
    if (tile) e.preventDefault();
    if (s.presented() >= 0) {
      s.dismiss();
      this.schedule();
      if (i < 0) return;
    }
    if (i >= 0) this.present(i);
  }

  /** Brings a tile forward at reading size, with its summary and a way to its page. */
  private present(i: number): void {
    const s = this.s!;
    this.hover(null);
    s.present(i);
    this.schedule();
  }

  private hover(e: PointerEvent | number | null): void {
    const i = typeof e === 'number' ? e : e ? this.els.indexOf((e.target as HTMLElement).closest<HTMLElement>('.tile')!) : -1;
    if (typeof e === 'object' && e && i < 0) return;
    this.hovered = i;
    const says = this.says;
    if (i < 0 || !this.s || this.s.presented() >= 0) {
      says.hidden = true;
      return;
    }
    const el = this.els[i];
    says.querySelector('b')!.textContent = el.dataset.name!;
    says.querySelector('p')!.textContent = el.dataset.summary!;
    says.querySelector('small')!.textContent = `${el.dataset.where} · click to open`;
    says.hidden = false;
    this.place();
  }

  /** Puts the card beside the hovered tile, on whichever side has room. */
  private place(): void {
    if (this.hovered < 0 || this.says.hidden) return;
    const b = this.els[this.hovered].getBoundingClientRect();
    const w = this.says.offsetWidth;
    const h = this.says.offsetHeight;
    const left = b.left + b.width / 2 - w / 2;
    const above = b.top - h - 12;
    this.says.style.left = `${Math.max(16, Math.min(innerWidth - w - 16, left))}px`;
    this.says.style.top = `${above > 70 ? above : b.bottom + 12}px`;
  }

  filter(slug: string): void {
    if (!this.s || this.view !== 'atlas') return;
    this.only = slug;
    showPicked(slug);
    const url = new URL(location.href);
    if (slug) url.searchParams.set('chapter', slug);
    else url.searchParams.delete('chapter');
    history.replaceState(history.state, '', url);
    this.on = -1;
    this.at = slug ? this.data.columns.findIndex((c) => c.slug === slug) : -1;
    this.settle();
  }

  private resize(): void {
    const s = this.s;
    if (!s) return;
    if (!live()) return this.destroy();
    this.size();
    s.resize(this.canvas.width, this.canvas.height, innerWidth, innerHeight);
    this.look(true);
  }

  // ── each frame ──

  schedule(): void {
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
      if (el.dataset.label === 'roadmap') {
        // Where the top middle of its pane lands on the screen.
        const u = parseFloat(el.style.width) / 2;
        const w = a[o + 3] * u + a[o + 15];
        el.style.transform = `translate(${(a[o] * u + a[o + 12]) / w - u}px, ${(a[o + 1] * u + a[o + 13]) / w}px)`;
      } else el.style.transform = `matrix3d(${a.subarray(o, o + 16).join(',')})`;
      // A flat name doesn't fade into the fog (which leaves panes at half or more), only out as the walk passes it.
      const op = el.dataset.label === 'roadmap' ? Math.min(1, a[o + OPACITY] * 2) : a[o + OPACITY];
      el.style.opacity = op >= 0.999 ? '' : op.toFixed(3);
      el.style.zIndex = String(i === top ? 99999 : Math.max(1, Math.round(60000 - a[o + DEPTH] * 600)));
    });
    const dim = s.dim();
    this.dimmer.hidden = dim <= 0.001;
    this.dimmer.style.opacity = dim.toFixed(3);
    this.place();
    if (moving) this.schedule();
  }
}

let scene: AtlasScene | null = null;

/** Marks the chosen chapter in the picker and names it on its button. */
function showPicked(slug: string): void {
  const menu = document.querySelector<HTMLElement>('[data-atlas-menu]');
  if (!menu) return;
  for (const b of menu.querySelectorAll<HTMLElement>('button')) {
    const on = b.dataset.chapter === slug;
    b.setAttribute('aria-pressed', String(on));
    if (on) document.querySelector('[data-atlas-pick-label]')!.textContent = slug ? b.firstChild!.textContent!.trim() : 'Every chapter';
  }
}

/** The chapter picker: a panel of chapters under its button, worked by pointer or keys. */
function picker(): void {
  const root = document.querySelector<HTMLElement>('[data-atlas-pick]');
  if (!root) return;
  const open = root.querySelector<HTMLButtonElement>('.pick-open')!;
  const menu = root.querySelector<HTMLElement>('[data-atlas-menu]')!;
  const items = [...menu.querySelectorAll<HTMLButtonElement>('button')];
  const show = (on: boolean, focus = false) => {
    menu.hidden = !on;
    open.setAttribute('aria-expanded', String(on));
    if (on) (items.find((b) => b.getAttribute('aria-pressed') === 'true') ?? items[0]).focus();
    else if (focus) open.focus();
  };
  const choose = (slug: string) => {
    show(false, true);
    if (scene) scene.filter(slug);
    else {
      showPicked(slug);
      document.getElementById(slug)?.scrollIntoView({ block: 'start' });
    }
  };
  open.addEventListener('click', () => show(menu.hasAttribute('hidden')));
  menu.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('button');
    if (b) choose(b.dataset.chapter!);
  });
  root.addEventListener('keydown', (e) => {
    if (menu.hidden) return;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    // "Every chapter" spans both columns; the chapters below it run in pairs.
    const col = (i: number) => (i - 1) % 2;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: at <= 2 ? -at : -2, ArrowDown: at === 0 ? 1 : 2 }[e.key];
    if (e.key === 'Escape') show(false, true);
    else if (step !== undefined && at >= 0) {
      const next = Math.max(0, Math.min(items.length - 1, at + step));
      if (!(e.key === 'ArrowLeft' && at > 0 && col(at) === 0) && !(e.key === 'ArrowRight' && at > 0 && col(at) === 1)) items[next].focus();
    } else if (e.key === 'Tab') show(false);
    else return;
    e.preventDefault();
  });
  document.addEventListener('pointerdown', (e) => {
    if (!menu.hidden && !root.contains(e.target as Node)) show(false);
  }, { signal: scene?.ac.signal });
  showPicked(new URLSearchParams(location.search).get('chapter') ?? '');
}

document.addEventListener('astro:before-swap', (e) => {
  // The world persists between the Atlas and the roadmap; anywhere else, it goes.
  if (scene && !(e as Event & { newDocument: Document }).newDocument.querySelector('[data-atlas]')) {
    scene.destroy();
    scene = null;
  }
});

document.addEventListener('astro:page-load', () => {
  const root = document.querySelector<HTMLElement>('[data-atlas]');
  const view = document.querySelector<HTMLElement>('[data-atlas-view]')?.dataset.atlasView as View | undefined;
  if (!root || !view) return;
  picker();
  if (scene && scene.root === root) {
    if (scene.view !== view) scene.setView(view);
    html.dataset.atlas = 'on';
    return;
  }
  scene?.destroy();
  scene = live() ? new AtlasScene(root, view) : null;
});
