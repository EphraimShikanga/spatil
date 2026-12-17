// Every chapter at once: the camera pulls back to a curved wall where each one is a window showing its scene.
import { holdOrb } from '../orb-corner';
import type { Landing } from './live';
import type { Pose } from './track';

/** In front of the whole track, so nothing else is near enough to show. */
const WALL_Z = 16;
/** Half the view's height at one unit, and where the horizon sits. */
const LENS = 0.3;
const SHIFT = 1 - (2 * 240) / 900;
const PICTURE = 10 / 16;
const NAME = 32;
/** How far the wall's ends come forward (units), and how far they turn to you (degrees). */
const CURVE = 0.09;
const TURN = 6;
/** How long a closed wall stays to fade out. */
const FADE_MS = 200;

export class Wall {
  pose: Pose | null = null;
  private readonly tiles: { i: number; n: number; el: HTMLElement; link: HTMLAnchorElement }[];
  private cols = 5;
  private selected = -1;
  private timer = 0;

  constructor(private readonly l: Landing) {
    const signal = l.ac.signal;
    this.tiles = l.els
      .map((el, i) => ({ i, el, n: Number(el.dataset.chapter), link: el.querySelector('a')! }))
      .filter(({ el }) => el.dataset.kind === 'chapter');
    for (const { n, link } of this.tiles) {
      link.addEventListener('pointerenter', () => this.select(n), { signal });
      link.addEventListener('focus', () => this.select(n), { signal });
      link.addEventListener('click', (e) => {
        e.preventDefault();
        this.go(n);
      }, { signal });
      link.querySelector('img')!.loading = 'eager';
    }
    l.root.querySelector('[data-overview-toggle]')!.addEventListener('click', () => l.setOverview(!l.track.overview), { signal });
    addEventListener('keydown', (e) => this.key(e), { signal, capture: true });
    signal.addEventListener('abort', () => {
      clearTimeout(this.timer);
      if (l.track.overview) holdOrb(null);
    });
  }

  open(): void {
    clearTimeout(this.timer);
    const here = this.l.track.current();
    this.layOut();
    this.show(true);
    for (const { n, el } of this.tiles) el.classList.toggle('here', n === here);
    for (const a of this.l.root.querySelectorAll<HTMLElement>('[data-about]')) a.classList.toggle('here', Number(a.dataset.about) === here);
    this.selected = -1;
    this.select(here);
    this.tiles[here].link.focus({ preventScroll: true });
    holdOrb('top_left');
  }

  close(): void {
    if (document.activeElement?.closest('[data-kind="chapter"]')) (document.activeElement as HTMLElement).blur();
    this.timer = window.setTimeout(() => this.show(false), FADE_MS);
    holdOrb(null);
  }

  /** Seats every chapter so the wall fills the screen beside the words about it, in reading order. */
  layOut(): void {
    const [w, h] = [innerWidth, innerHeight];
    const wide = w > 1000;
    const phone = w <= 860;
    const about = wide ? Math.round(Math.min(400, Math.max(290, w * 0.235))) : 0;
    const left = wide ? 40 + about + 64 : phone ? 16 : 112;
    const [right, top, bottom] = [w - (phone ? 16 : 48), phone ? 152 : 92, h - (phone ? 20 : 40)];
    const gap = phone ? 12 : 28;
    const under = NAME + (phone ? 14 : 16);
    this.cols = phone ? 3 : 5;
    const rows = Math.ceil(this.tiles.length / this.cols);
    const tw = Math.min((right - left - gap * (this.cols - 1)) / this.cols, ((bottom - top + 16) / rows - under) / PICTURE);
    const th = tw * PICTURE;
    const used = { w: tw * this.cols + gap * (this.cols - 1), h: rows * (th + under) - 16 };
    const x0 = left + Math.max(0, (right - left - used.w) / 2);
    const y0 = top + Math.max(0, (bottom - top - used.h) * 0.4);

    const x = this.l.data.chapters[this.l.track.current()].x;
    const away = h / (2000 * LENS);
    const up = (py: number) => (1 - (2 * py) / h - SHIFT) * LENS;
    // The floor runs just below the last row.
    const eye = 0.01 - up(y0 + used.h + 8) * away;
    this.pose = [x, eye, WALL_Z + away, 0, 0, SHIFT, (2 * Math.atan(LENS) * 180) / Math.PI];
    const s = this.l.spatil!;
    this.tiles.forEach(({ i, el }, k) => {
      const [col, row] = [k % this.cols, Math.floor(k / this.cols)];
      const side = phone ? 0 : (2 * col) / (this.cols - 1) - 1;
      const z = CURVE * side * side;
      const d = away - z;
      const [cx, cy] = [x0 + col * (tw + gap) + tw / 2, y0 + row * (th + under) + th / 2];
      s.seat(i, x + ((2 * cx) / w - 1) * LENS * (w / h) * d, eye + up(cy) * d, WALL_Z + z, -TURN * side, (tw * d) / away / 1000, (th * d) / away / 1000);
      el.style.width = `${(tw * d) / away}px`;
      el.style.height = `${(th * d) / away}px`;
    });
    const css = this.l.root.style;
    css.setProperty('--about-w', `${about}px`);
    css.setProperty('--about-y', `${Math.max(176, y0)}px`);
    css.setProperty('--keys-y', `${y0 + (rows - 1) * (th + under)}px`);
    css.setProperty('--keys-x', `${x0 + 2 * (tw + gap)}px`);
    css.setProperty('--keys-h', `${th}px`);
  }

  private show(on: boolean): void {
    for (const { i, el } of this.tiles) {
      el.hidden = !on;
      this.l.spatil?.set_hidden(i, !on);
    }
    this.l.schedule();
  }

  private select(n: number): void {
    if (n === this.selected) return;
    this.selected = n;
    for (const t of this.tiles) t.el.classList.toggle('on', t.n === n);
    for (const a of this.l.root.querySelectorAll<HTMLElement>('[data-about]')) a.hidden = Number(a.dataset.about) !== n;
  }

  private go(n: number): void {
    this.l.setOverview(false);
    scrollTo({ top: this.l.track.scrollFor(n), behavior: 'instant' });
  }

  private key(e: KeyboardEvent): void {
    if (!this.l.track.overview || e.ctrlKey || e.metaKey || e.altKey) return;
    const menu = document.querySelector<HTMLElement>('nav#site-menu');
    if ((menu && !menu.hidden) || document.querySelector('dialog[open]')) return;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -this.cols, ArrowDown: this.cols, Home: -Infinity, End: Infinity }[e.key];
    if (step === undefined) return;
    e.preventDefault();
    const last = this.tiles.length - 1;
    const to = Number.isFinite(step) ? this.selected + step : step < 0 ? 0 : last;
    // Down from above the short last row lands on its end; past an edge, it stays.
    const n = to > last && step === this.cols && Math.floor(this.selected / this.cols) < Math.floor(last / this.cols) ? last : to;
    if (n >= 0 && n <= last) this.tiles[n].link.focus({ preventScroll: true });
  }
}
