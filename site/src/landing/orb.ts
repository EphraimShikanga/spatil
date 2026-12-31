// The control centre, live in chapters 5 and 6: the site's orb becomes Familiar's own, drawn on
// a canvas over the page, and goes back to being the site's when the chapters are left.
import { standOrb } from '../orb-corner';
import type { Landing } from './live';
import { toast } from './memory';
import { NIGHT_K, setScene } from './touch';

export interface FamiliarView {
  resize(w: number, h: number, cssW: number, cssH: number, zoom: number): void;
  frame(now: number): boolean;
  events(): string;
  motion(x: number, y: number): boolean;
  hit(x: number, y: number): boolean;
  press(x: number, y: number, right: boolean): boolean;
  release(x: number, y: number): boolean;
  scroll(x: number, y: number, notches: number): boolean;
  key(key: string, shift: boolean): boolean;
  open(): void;
  open_panel(name: string): void;
  open_plan(): void;
  close(): void;
  expanded(): boolean;
  notify(): void;
  play(on: boolean): void;
  playing(): boolean;
  play_exchange(clipboard: boolean): void;
  set_exchange(clipboard: boolean): void;
  end_exchange(): void;
  set_windows(json: string): void;
  set_aether(on: boolean): void;
  set_night_light(on: boolean): void;
  set_cut(cut: boolean): void;
  set_corner(corner: string): void;
  place_orb(x: number, y: number): void;
  set_idle(idle: boolean): void;
  flight(): Float32Array;
  apply_config(toml: string): string;
  rect_of(name: string): Float32Array;
  report(): string;
  free(): void;
}

export type FamiliarEvent =
  | { kind: 'site_menu' | 'settings' | 'toggle_scene' | 'spread_out' | 'undo' }
  | { kind: 'night_light' | 'keep_awake'; on: boolean }
  | { kind: 'corner'; corner: string }
  | { kind: 'pane'; pane: number }
  | { kind: 'panes'; panes: number[] }
  | { kind: 'phase'; phase: string }
  | { kind: 'step'; step: number }
  | { kind: 'say'; text: string };

const html = document.documentElement;
const FONTS = ['Light', 'Regular', 'Medium', 'Bold'].map((w) => `/fonts/NotoSans-${w}.ttf`);
const DPR_CAP = 2;
/** Familiar's card and its margins, which a phone's width must hold. */
const CARD_W = 396;
const WIDE = 860;
const SETTLE_MS = 560;
const GO_HOME_MS = 420;
const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el as HTMLElement | null)?.isContentEditable;
const reduced = () => html.dataset.motion === 'reduce';

export class FamiliarHost {
  /** Whether the orb on show is Familiar's. */
  shown = false;
  /** Called with each thing Familiar's clicks ask of the page. */
  readonly onEvent: ((e: FamiliarEvent) => void)[] = [];
  private view: FamiliarView | null = null;
  private loading: Promise<void> | null = null;
  private readonly canvas: HTMLCanvasElement;
  private readonly orb = document.querySelector<HTMLElement>('button[data-orb]')!;
  private readonly chapters: number[];
  private raf = 0;
  private rest = 0;
  private pending = 0;
  private over = false;
  private idle = false;
  private keepsAwake = true;
  private placed = '';
  private config = '';

  constructor(private readonly l: Landing) {
    this.canvas = l.root.querySelector('[data-familiar-canvas]')!;
    const n = (slug: string) => l.data.chapters.findIndex((c) => c.slug === slug);
    this.chapters = [n('familiar'), n('ask')];
    l.onChapter.push(() => this.sync());
    const signal = l.ac.signal;
    const watch = new MutationObserver(() => this.sync());
    watch.observe(html, { attributes: true, attributeFilter: ['data-familiar', 'data-hud', 'data-scene', 'data-motion'] });
    watch.observe(l.root, { attributes: true, attributeFilter: ['data-overview'] });
    addEventListener('resize', () => this.resize(), { signal, passive: true });
    document.addEventListener('visibilitychange', () => this.kick(), { signal });
    signal.addEventListener('abort', () => {
      watch.disconnect();
      cancelAnimationFrame(this.raf);
      clearTimeout(this.rest);
      clearTimeout(this.pending);
      this.giveBack(false);
      this.view?.free();
      this.view = null;
    });
    this.wireInput(signal);
    this.sync();
  }

  get chapter(): number {
    return this.chapters.indexOf(this.l.track.current());
  }

  /** Whether this chapter's orb is Familiar's. */
  get here(): boolean {
    return this.chapter >= 0 && !this.l.track.overview && html.dataset.familiar !== 'off' && html.dataset.hud !== 'off';
  }

  /** Does something with Familiar, once it has loaded. */
  with(act: (view: FamiliarView) => void): void {
    this.load().then(() => {
      if (!this.view) return toast(this.l, 'The control centre could not start in this browser.');
      if (!this.here) return;
      if (!this.shown) this.take();
      clearTimeout(this.pending);
      act(this.view);
      this.kick();
    });
  }

  setIdle(on: boolean): void {
    this.idle = on;
    this.view?.set_idle(on);
    this.kick();
  }

  nightLight(on: boolean): void {
    this.view?.set_night_light(on);
    this.kick();
  }

  /** Which request the next hold of the orb asks. */
  exchange(clipboard: boolean): void {
    this.view?.set_exchange(clipboard);
  }

  /** The config the page's settings pane has written so far. */
  configure(toml: string): string {
    this.config = toml;
    const error = this.view?.apply_config(toml) ?? '';
    this.kick();
    return error;
  }

  private load(): Promise<void> {
    return (this.loading ??= this.start().catch((err) => console.info('Spatil: the control centre could not start.', err)));
  }

  private async start(): Promise<void> {
    const mod = this.l.mod!;
    const files = await Promise.all(FONTS.map(async (url) => {
      const got = await fetch(url);
      if (!got.ok) throw new Error(`${url}: ${got.status}`);
      return new Uint8Array(await got.arrayBuffer());
    }));
    mod.load_fonts(files);
    this.sizeCanvas();
    const view = await mod.FamiliarView.start(this.canvas, this.l.build);
    if (this.l.ac.signal.aborted) return view.free();
    this.view = view;
    this.resize();
    view.set_windows(JSON.stringify(this.windows()));
    if (this.config) view.apply_config(this.config);
  }

  // ── the orb changes hands ──

  private sync(): void {
    const near = this.chapters.some((n) => Math.abs(n - this.l.track.current()) <= 1);
    if (near && !this.loading) this.load().then(() => this.sync());
    const v = this.view;
    if (!v) return;
    v.set_aether(html.dataset.scene === 'aether');
    v.set_cut(reduced());
    if (this.here) {
      const entered = this.entered !== this.chapter;
      if (!this.shown) this.take();
      if (entered) this.enter();
    } else if (this.shown) this.leave();
    this.kick();
  }

  private entered = -1;

  private enter(): void {
    this.entered = this.chapter;
    const v = this.view!;
    v.set_windows(JSON.stringify(this.windows()));
    v.end_exchange();
    this.awake(this.keepsAwake);
    clearTimeout(this.pending);
    // On a phone the card would cover the chapter, so it waits to be asked for.
    if (innerWidth < WIDE) return v.close();
    this.pending = window.setTimeout(() => {
      if (!this.here) return;
      if (this.chapter === 1) v.open_plan();
      else v.open();
      this.kick();
    }, reduced() ? 0 : SETTLE_MS);
  }

  private take(): void {
    const v = this.view!;
    const r = this.orb.getBoundingClientRect();
    const stored = localStorage.getItem('spatil.orb');
    v.set_corner(stored ?? 'bottom_right');
    if (r.width && !reduced()) v.place_orb(r.left + r.width / 2, r.top + r.height / 2);
    this.shown = true;
    this.canvas.hidden = false;
    this.setCorner(stored ?? 'bottom_right');
  }

  private leave(): void {
    clearTimeout(this.pending);
    this.entered = -1;
    this.awake(false);
    const v = this.view!;
    const open = v.expanded();
    v.end_exchange();
    v.close();
    this.over = false;
    this.canvas.style.pointerEvents = 'none';
    this.pending = window.setTimeout(() => !this.here && this.giveBack(true), open && !reduced() ? 360 : 0);
  }

  /** Hides Familiar; the site's orb flies home from where it stood. */
  private giveBack(fly: boolean): void {
    if (!this.shown) return;
    const from = this.view?.rect_of('orb') ?? [];
    this.shown = false;
    this.canvas.hidden = true;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    clearTimeout(this.rest);
    delete html.dataset.familiarLive;
    standOrb();
    if (this.idle) html.removeAttribute('data-idle-cursor');
    if (!fly || reduced() || from.length < 4) return;
    const to = this.orb.getBoundingClientRect();
    const [dx, dy] = [from[0] + from[2] / 2 - to.left - to.width / 2, from[1] + from[3] / 2 - to.top - to.height / 2];
    this.orb.animate([{ translate: `${dx}px ${dy}px`, scale: from[2] / to.width }, { translate: '0 0', scale: 1 }], { duration: GO_HOME_MS, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
  }

  private setCorner(corner: string): void {
    html.dataset.familiarLive = corner;
    html.dataset.orb = corner;
  }

  private awake(on: boolean): void {
    if (on) this.l.awake.add('familiar');
    else this.l.awake.delete('familiar');
  }

  // ── drawing, only while something moves ──

  kick(): void {
    clearTimeout(this.rest);
    if (!this.raf && this.shown && this.view && !document.hidden) this.raf = requestAnimationFrame((now) => this.draw(now));
  }

  private draw(now: number): void {
    this.raf = 0;
    const v = this.view;
    if (!v || !this.shown) return;
    const moving = v.frame(now);
    for (const e of JSON.parse(v.events()) as FamiliarEvent[]) this.handle(e);
    if (!this.shown) return;
    this.follow();
    if (this.idle) this.fly();
    if (moving) this.kick();
    // The clock still ticks over once a second.
    else this.rest = window.setTimeout(() => this.kick(), 1000);
  }

  /** Keeps the site's own orb, unseen but still focusable, where Familiar's is. */
  private follow(): void {
    const r = this.view!.rect_of('orb');
    if (r.length < 4) return;
    const at = `${Math.round(r[0])}px ${Math.round(r[1])}px ${Math.round(r[2])}px`;
    if (at === this.placed) return;
    this.placed = at;
    const [x, y, size] = at.split(' ');
    html.style.setProperty('--familiar-x', x);
    html.style.setProperty('--familiar-y', y);
    html.style.setProperty('--familiar-size', size);
  }

  private fly(): void {
    const cursor = this.l.root.querySelector<HTMLElement>('[data-fake-cursor]')!;
    const f = this.view!.flight();
    cursor.hidden = f.length === 0 || f[6] === 0;
    html.toggleAttribute('data-idle-cursor', !cursor.hidden);
    if (cursor.hidden) return;
    cursor.style.opacity = f[2].toFixed(3);
    cursor.style.transform = `translate(${f[0] - 5}px, ${f[1] - 3}px) rotate(${f[3]}rad) scale(${f[4]})`;
  }

  private sizeCanvas(): void {
    const dpr = Math.min(DPR_CAP, devicePixelRatio || 1);
    this.canvas.width = Math.round(innerWidth * dpr);
    this.canvas.height = Math.round(innerHeight * dpr);
  }

  private resize(): void {
    if (!this.view) return;
    this.sizeCanvas();
    this.view.resize(this.canvas.width, this.canvas.height, innerWidth, innerHeight, Math.min(1, innerWidth / CARD_W));
    this.kick();
  }

  // ── what its clicks ask of the page ──

  private handle(e: FamiliarEvent): void {
    const s = this.l.spatil!;
    if (e.kind === 'corner') {
      localStorage.setItem('spatil.orb', e.corner);
      this.setCorner(e.corner);
    } else if (e.kind === 'site_menu') {
      // After this click, so the menu's own handlers see it open.
      setTimeout(() => this.orb.click());
    } else if (e.kind === 'toggle_scene') setScene(html.dataset.scene === 'aether' ? 'strata' : 'aether');
    else if (e.kind === 'night_light') this.l.nightLight(e.on ? NIGHT_K : 6500);
    else if (e.kind === 'keep_awake') {
      this.keepsAwake = e.on;
      this.awake(e.on);
    } else if (e.kind === 'say') toast(this.l, e.text);
    else if (e.kind === 'spread_out') this.l.setOverview(true);
    else if (e.kind === 'pane' || e.kind === 'panes') {
      const i = e.kind === 'pane' ? e.pane : e.panes[0];
      const chapter = Number(this.l.els[i]?.dataset.chapter ?? -1);
      if (chapter === this.l.track.current()) {
        if (e.kind === 'pane') s.frame_pane(i);
        else s.unframe();
      } else if (chapter > 0) scrollTo({ top: this.l.track.scrollFor(chapter), behavior: reduced() ? 'instant' : 'smooth' });
      this.l.schedule();
    }
    for (const f of this.onEvent) f(e);
  }

  /** This chapter's panes and the next chapter's, as the Windows and Map panels list them. */
  private windows() {
    const { els, data } = this.l;
    const n = this.l.track.current();
    const c = data.chapters[n] ?? data.chapters[1];
    const next = data.chapters[Math.min(n + 1, data.chapters.length - 1)];
    const named = (chapter: number) =>
      els
        .map((el, i) => ({ el, i, p: data.panes[i] }))
        .filter(({ el, p }) => el.dataset.kind === 'feature' && el.dataset.key !== 'shelf' && p.chapter === chapter)
        .sort((a, b) => b.p.pos[2] - a.p.pos[2]);
    const window = ({ i, p }: { i: number; p: { title: string; pos: number[] } }, at: [number, number], focused = false) => ({ pane: i, app: p.title, title: c.title, at, turn: 0, focused });
    const own = named(n);
    const spread: [number, number][] = [[110, 78], [156, 66], [206, 78]];
    const group = own.slice(0, 3).map((w, k) => window(w, spread[k], k === 0));
    const later = named(next.n).slice(0, 2).map((w, k) => ({ ...window(w, [132 + k * 44, 24]), title: next.title }));
    const lone = own.slice(3, 5).map((w, k) => window(w, k ? [262, 110] : [34, 120]));
    return {
      groups: [
        { name: c.title, where: 'In front of you', windows: group },
        ...(later.length && next.n !== n ? [{ name: next.title, where: 'One stop on', windows: later }] : []),
      ],
      lone,
    };
  }

  // ── input ──

  private wireInput(signal: AbortSignal): void {
    const opts = { signal, capture: true } as const;
    // The page's own layers above Familiar keep their input.
    const above = (e: Event) => (e.target as Element | null)?.closest?.('.orb-root, dialog, .inspector') != null;
    const take = (e: Event) => {
      e.preventDefault();
      e.stopImmediatePropagation();
    };
    const pointAt = (over: boolean) => {
      this.over = over;
      this.canvas.style.pointerEvents = over ? 'auto' : 'none';
    };
    let held = -1;
    let swallow = false;
    addEventListener('pointermove', (e) => {
      if (!this.shown || (held < 0 && above(e))) return;
      const was = this.over;
      pointAt(this.view!.motion(e.clientX, e.clientY) || held >= 0);
      if (this.over || was) this.kick();
      if (held >= 0) e.stopImmediatePropagation();
    }, { ...opts, passive: true });
    addEventListener('pointerdown', (e) => {
      swallow = false;
      if (!this.shown || above(e) || e.button === 1) return;
      const v = this.view!;
      const hit = v.hit(e.clientX, e.clientY);
      if (!hit && (e.target as Element).closest?.('.card-frame .card')) return;
      const taken = v.press(e.clientX, e.clientY, e.button === 2);
      this.kick();
      if (!taken) return;
      take(e);
      held = e.pointerId;
      swallow = true;
      pointAt(true);
      this.canvas.setPointerCapture(e.pointerId);
      (document.activeElement as HTMLElement | null)?.blur?.();
    }, opts);
    const up = (e: PointerEvent) => {
      if (held !== e.pointerId) return;
      held = -1;
      this.view?.release(e.clientX, e.clientY);
      this.kick();
      take(e);
      // A finger sends no move on its way to the next tap, so let go of the page here.
      if (e.pointerType !== 'mouse') pointAt(false);
    };
    addEventListener('pointerup', up, opts);
    addEventListener('pointercancel', up, opts);
    addEventListener('click', (e) => {
      if (!swallow || e.detail === 0) return;
      swallow = false;
      take(e);
    }, opts);
    addEventListener('contextmenu', (e) => {
      if (this.shown && !above(e) && this.view!.hit(e.clientX, e.clientY)) take(e);
    }, opts);
    // A finger on Familiar neither scrolls the page nor clicks what is under it.
    addEventListener('touchstart', (e) => {
      const t = e.changedTouches[0];
      if (this.shown && !above(e) && t && (held >= 0 || this.view!.hit(t.clientX, t.clientY))) e.preventDefault();
    }, { ...opts, passive: false });
    addEventListener('wheel', (e) => {
      if (!this.shown || above(e) || e.ctrlKey) return;
      const notches = -e.deltaY / (e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 3 : 100);
      if (!this.view!.scroll(e.clientX, e.clientY, Math.max(-2, Math.min(2, notches)))) return;
      take(e);
      this.kick();
    }, { ...opts, passive: false });
    addEventListener('keydown', (e) => {
      if (!this.shown || e.ctrlKey || e.metaKey || e.altKey || above(e) || typing(document.activeElement)) return;
      const menu = document.querySelector<HTMLElement>('nav#site-menu');
      if ((menu && !menu.hidden) || document.querySelector('dialog[open]')) return;
      if (e.key === 'Escape' && document.querySelector('.pane.presented')) return;
      // A focused button keeps its own keys; Escape is Familiar's first.
      if (e.key !== 'Escape' && document.activeElement instanceof HTMLButtonElement) return;
      if (!this.view!.key(e.key, e.shiftKey)) return;
      take(e);
      this.kick();
    }, opts);
  }
}

/** Where the calendar stands while its alert shows: forward, beside the card. */
const SENDER: [number, number, number] = [0.14, 0.225, 0.5];
const ARRIVE_MS = 420;

export function wireFamiliar(l: Landing): void {
  const signal = l.ac.signal;
  const host = new FamiliarHost(l);
  l.familiar = host;
  const pane = (slug: string) => l.els.find((el) => el.dataset.slug === slug);
  const on = (el: Element | null | undefined, f: () => void) => el?.addEventListener('click', f, { signal });

  for (const b of l.root.querySelectorAll<HTMLButtonElement>('[data-act]')) {
    on(b, () => {
      if (b.dataset.act === 'open') host.with((v) => v.open());
      else if (b.dataset.act === 'notify') host.with((v) => v.notify());
      else host.with((v) => {
        v.play(!v.playing());
        b.setAttribute('aria-pressed', String(v.playing()));
        b.textContent = v.playing() ? 'Stop the track' : 'Play a track';
      });
    });
  }
  on(pane('capture-panel')?.querySelector('[data-try]'), () => host.with((v) => v.open_panel('capture')));
  l.onNight.push((v) => host.nightLight(v));

  // ── a notification beside its window instead of in the corner ──
  const bubble = l.els.findIndex((el) => el.dataset.key === 'notice');
  const from = l.els.findIndex((el) => el.dataset.slug === 'calendar');
  const ask = pane('notifications-in-place')?.querySelector<HTMLButtonElement>('[data-try]');
  if (bubble < 0 || from < 0 || !ask) return;
  const s = l.spatil!;
  s.tether(bubble, from);
  const chip = l.root.querySelector('[data-preview-for="notifications-in-place"]');
  let arriving = 0;
  // The calendar steps forward to send it, so what the alert belongs to is plain.
  const show = (v: boolean) => {
    l.els[from].toggleAttribute('data-sending', v);
    l.root.toggleAttribute('data-alert', v);
    if (v) {
      if (s.presented() >= 0) s.dismiss();
      host.with((view) => view.close());
      s.stand(from, ...SENDER);
      toast(l, 'The alert stays with the window that sent it. Drag the calendar, and it follows.');
    } else s.send_home(from, false);
    clearTimeout(arriving);
    const reveal = () => {
      l.els[bubble].hidden = !v;
      s.set_hidden(bubble, !v);
      l.schedule();
    };
    if (v) arriving = window.setTimeout(reveal, reduced() ? 0 : ARRIVE_MS);
    else reveal();
    for (const b of [ask, chip]) b?.setAttribute('aria-pressed', String(v));
    l.schedule();
  };
  on(ask, () => show(!l.els[from].hasAttribute('data-sending')));
  for (const b of l.els[bubble].querySelectorAll('button')) on(b, () => show(false));
  l.onChapter.push(() => l.els[from].hasAttribute('data-sending') && show(false));
  signal.addEventListener('abort', () => clearTimeout(arriving));
}
