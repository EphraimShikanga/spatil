// The live landing: loads Spatil's wasm, hands the poster over to the world, and keeps the
// canvas and the DOM panes in step with one camera.
import type { ChapterPlace } from './layout';
import { Track, type Pose } from './track';
import { Wall } from './overview';
import { wireTouches } from './touch';
import { wirePreviews } from './previews';
import { wireMemory } from './memory';
import { wireIdle } from './idle';
import { wireSound } from './sound';
import { wireWorlds } from './worlds';
import { wireFamiliar, type FamiliarHost, type FamiliarView } from './familiar';
import { wireAsk } from './ask';
import { wireSettings } from './settings';
import { wireLaptop } from './laptop';
import { wireScreens, type ScreensModule } from './screens';
import { wirePasses } from './passes';

export interface Spatil {
  frame(now: number): boolean;
  panes(): Float32Array;
  resize(w: number, h: number, cssW: number, cssH: number): void;
  camera_goal(p: Float32Array): void;
  camera_cut(p: Float32Array): void;
  camera(): Float32Array;
  set_origin(chapter: number, x: number, y: number, z: number): void;
  set_reveal(goal: number): void;
  reveal(): number;
  set_cut(cut: boolean): void;
  place_on_screen(i: number, x: number, y: number, w: number, h: number, z: number): void;
  set_hidden(i: number, hidden: boolean): void;
  grab(i: number, x: number, y: number, now: number): void;
  drag(x: number, y: number, now: number): void;
  release(now: number): boolean;
  minimized(i: number): boolean;
  send_home(i: number, atOnce: boolean): void;
  stand(i: number, x: number, y: number, z: number): void;
  restore(i: number): void;
  present(i: number): void;
  dismiss(): void;
  presented(): number;
  dim(): number;
  tether(child: number, parent: number): void;
  untether(i: number): void;
  bend(panes: Uint32Array, amount: number): void;
  tidy(i: number, back: boolean): void;
  frame_pane(i: number): void;
  unframe(): void;
  set_aether(on: boolean): void;
  seat(i: number, x: number, y: number, z: number, yaw: number, w: number, h: number): void;
  is_aether(): boolean;
  aether(): number;
  set_pass(name: string, on: boolean): void;
  apply_config(toml: string): string;
  console(line: string): string;
  backend(): string;
  adapter(): string;
  undo(): number;
  arrangement(): string;
  apply_arrangement(text: string): boolean;
  timeline_span(): Float64Array;
  show_time(t: number): void;
  end_show(): void;
  start_replay(): boolean;
  stop_replay(): void;
  replaying(): boolean;
  replay_progress(): number;
  inspect(i: number): string;
  bundle(): string;
  ambient_step(value: number, velocity: number, goal: number, dtMs: number): Float32Array;
  voices(panes: Uint32Array): Float32Array;
  set_tidewater(on: boolean): void;
  world_mix(): number;
  set_present_at(x: number, y: number): void;
  mirrors(panes: Uint32Array): Float32Array;
  set_hour(hour: number): void;
  set_calm(calm: boolean): void;
  set_reach(left: number, right: number, top: number): void;
  gather(): boolean;
  free(): void;
}

export interface Module {
  default: (opts: { module_or_path: string }) => Promise<unknown>;
  Spatil: { start(canvas: HTMLCanvasElement, backend: string, layout: string, w: number, h: number): Promise<Spatil> };
  FamiliarView: { start(canvas: HTMLCanvasElement, backend: string): Promise<FamiliarView> };
  ScreensView: ScreensModule;
  load_fonts(files: Uint8Array[]): void;
  accents(): string;
  night_light(kelvin: number): Float32Array;
  blur(gap: number): number;
  pull_focus(current: number, target: number, dt: number): number;
  see_through(distance: number, farthest: number): boolean;
  in_lasso(outline: Float32Array, x: number, y: number): boolean;
  command_json(line: string): string;
  idle_flight(ambient: number, px: number, py: number, cx: number, cy: number, radius: number, secondAngle: number): Float32Array;
}

interface WorldData {
  panes: { chapter: number; hidden: boolean; title: string; pos: [number, number, number] }[];
  chapters: ChapterPlace[];
}

export const STRIDE = 20;
/** Offsets into a pane's `STRIDE` floats from `Spatil.panes()`. */
export const DISTANCE = 17;
const html = document.documentElement;
const DPR_CAP = 2;
const LEAD_PAD = 44;
/** How long a pane takes to leave the front for another, ms. */
const LEAVE_MS = 600;

async function pickBuild(): Promise<'webgpu' | 'webgl'> {
  const gpu = (navigator as Navigator & { gpu?: { requestAdapter(): Promise<unknown> } }).gpu;
  if (gpu && !new URLSearchParams(location.search).has('webgl')) {
    try {
      if (await gpu.requestAdapter()) return 'webgpu';
    } catch {
      /* no adapter: WebGL2 */
    }
  }
  return 'webgl';
}

export class Landing {
  readonly ac = new AbortController();
  readonly data: WorldData;
  readonly track: Track;
  readonly els: HTMLElement[];
  readonly canvas: HTMLCanvasElement;
  readonly dimmer: HTMLElement;
  spatil: Spatil | null = null;
  mod: Module | null = null;
  /** Called with the chapter's number whenever another chapter comes into view. */
  readonly onChapter: ((n: number) => void)[] = [];
  /** Called after every drawn frame with the panes' exported floats and the frame's time. */
  readonly onFrame: ((panes: Float32Array, now: number) => void)[] = [];
  /** Called when the world comes to rest and the page stops drawing. */
  readonly onRest: (() => void)[] = [];
  /** Called when night light goes on or off. */
  readonly onNight: ((on: boolean) => void)[] = [];
  /** What keeps the page from dimming when nobody is looking. */
  readonly awake = new Set<string>();
  familiar: FamiliarHost | null = null;
  build: 'webgpu' | 'webgl' = 'webgl';
  private wall: Wall | null = null;
  private raf = 0;
  private presented = -1;
  private chapterShown = -1;

  constructor(readonly root: HTMLElement) {
    this.data = JSON.parse(document.getElementById('world-data')!.textContent!);
    this.track = new Track(this.data.chapters);
    this.els = [...root.querySelectorAll<HTMLElement>('[data-world] > .pane')];
    this.canvas = root.querySelector('[data-canvas]')!;
    this.dimmer = root.querySelector('[data-dimmer]')!;
    const opts = { signal: this.ac.signal, passive: true } as const;
    addEventListener('scroll', () => this.onScroll(), opts);
    addEventListener('resize', () => this.onResize(), opts);
    document.addEventListener('visibilitychange', () => this.schedule(), opts);
    root.querySelector('[data-live-on]')?.addEventListener('click', () => {
      localStorage.setItem('spatil.live', 'on');
      html.dataset.live = 'pending';
      this.start();
    }, { signal: this.ac.signal });
    this.onScroll();
    if (html.dataset.live === 'pending') this.start();
  }

  destroy(): void {
    this.ac.abort();
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.spatil?.free();
    this.spatil = null;
  }

  async start(): Promise<void> {
    try {
      const build = await pickBuild();
      const base = `/wasm/${build}/spatil_web`;
      const mod = (await import(/* @vite-ignore */ `${base}.js`)) as Module;
      await mod.default({ module_or_path: `${base}_bg.wasm` });
      if (this.ac.signal.aborted) return;
      this.sizeCanvas();
      const [x, y, z, pitch, yaw, shift, fovy] = this.track.poster;
      const layout = JSON.stringify({ pose: { eye: [x, y, z], pitch, yaw, shift, fovy }, panes: this.data.panes });
      const spatil = await mod.Spatil.start(this.canvas, build, layout, innerWidth, innerHeight);
      if (this.ac.signal.aborted) {
        spatil.free();
        return;
      }
      this.build = build;
      this.mod = mod;
      this.spatil = spatil;
    } catch (err) {
      console.info('Spatil: no live scene, showing the posters instead.', err);
      html.dataset.live = 'off';
      return;
    }
    const s = this.spatil;
    s.set_cut(html.dataset.motion === 'reduce');
    s.set_aether(html.dataset.scene === 'aether');
    this.handover();
    html.dataset.live = 'on';
    html.dataset.backend = s.backend().toLowerCase();
    this.wall = new Wall(this);
    wireTouches(this);
    wirePreviews(this);
    wireMemory(this);
    wireIdle(this);
    wireSound(this);
    wireWorlds(this);
    wireFamiliar(this);
    wireAsk(this);
    wireSettings(this);
    wireLaptop(this);
    wireScreens(this);
    wirePasses(this);
    this.update(true);
  }

  /** Places the flat page's headline and screenshot in the world exactly where CSS drew them. */
  handover(): void {
    const s = this.spatil!;
    const lead = this.root.querySelector<HTMLElement>('[data-lead] > *')!;
    const shot = this.root.querySelector<HTMLElement>('[data-shot]')!;
    const rect = (el: HTMLElement) => {
      const b = el.getBoundingClientRect();
      return [b.left, b.top + scrollY, b.width, b.height] as const;
    };
    // The headline's pane has room around its text, which stays where CSS drew it.
    const t = rect(lead);
    const pad = Math.min(LEAD_PAD, t[0]);
    this.root.style.setProperty('--lead-pad', `${pad}px`);
    const [lr, sr] = [[t[0] - pad, t[1] - pad, t[2] + 2 * pad, t[3] + 2 * pad] as const, rect(shot)];
    this.track.fitPoster(sr[1] + sr[3]);
    s.camera_cut(new Float32Array(this.track.poster));
    for (const [kind, r] of [['lead', lr], ['shot', sr]] as const) {
      const i = this.els.findIndex((el) => el.dataset.kind === kind);
      s.place_on_screen(i, r[0], r[1], r[2], r[3], 0);
      this.els[i].style.width = `${r[2]}px`;
      this.els[i].style.height = `${r[3]}px`;
    }
    this.track.read();
    s.camera_cut(new Float32Array(this.track.pose()));
    s.set_reveal(this.track.reveal());
  }

  private sizeCanvas(): void {
    const dpr = Math.min(DPR_CAP, devicePixelRatio || 1);
    this.canvas.width = Math.round(innerWidth * dpr);
    this.canvas.height = Math.round(innerHeight * dpr);
  }

  private onResize(): void {
    this.track.build();
    if (this.spatil) {
      this.sizeCanvas();
      this.spatil.resize(this.canvas.width, this.canvas.height, innerWidth, innerHeight);
      if (this.track.overview) this.hangWall();
      else if (this.track.reveal() < 0.02) this.handover();
    }
    this.update(true);
  }

  private onScroll(): void {
    if (this.track.overview) this.setOverview(false);
    this.update(false);
  }

  /** Points the camera where the scroll says, and shows the chapter in view. */
  update(cut: boolean): void {
    const t = this.track;
    t.read();
    const n = t.current();
    if (n !== this.chapterShown) this.showChapter(n);
    const s = this.spatil;
    if (s) {
      const pose = new Float32Array(t.pose());
      // A replay flies the camera itself.
      if (s.replaying()) {
        this.schedule();
        return;
      }
      if (cut) s.camera_cut(pose);
      else s.camera_goal(pose);
      s.set_reveal(t.reveal());
      this.schedule();
    }
  }

  private showChapter(n: number): void {
    const prev = this.chapterShown;
    this.chapterShown = n;
    const c = this.data.chapters[n];
    for (const card of this.root.querySelectorAll<HTMLElement>('[data-chapter-card]')) card.classList.toggle('active', Number(card.dataset.chapterCard) === n);
    this.count();
    this.root.dataset.chapter = c.slug;
    this.root.toggleAttribute('data-past-shape', n >= 4);
    const url = n === 0 ? location.pathname + location.search : `#${c.slug}`;
    if (prev !== -1 && url !== location.hash && !(n === 0 && !location.hash)) history.replaceState(history.state, '', url);
    this.spatil?.set_origin(n, c.x, 0, c.z);
    if (prev === 3) this.spatil?.unframe();
    for (const f of this.onChapter) f(n);
  }

  setOverview(on: boolean): void {
    const t = this.track;
    if (t.overview === on || !this.wall || !this.spatil) return;
    if (on && this.spatil.presented() >= 0) this.spatil.dismiss();
    t.overview = on;
    this.root.toggleAttribute('data-overview', on);
    if (on) this.hangWall(true);
    else this.wall.close();
    this.count();
    this.update(false);
  }

  private hangWall(open = false): void {
    if (open) this.wall!.open();
    else this.wall!.layOut();
    this.track.wall = this.wall!.pose;
  }

  /** The corner's chapter number, which opens the overview and closes it. */
  private count(): void {
    const n = this.track.current();
    const on = this.track.overview;
    const pad = (v: number) => String(v).padStart(2, '0');
    this.root.querySelector('[data-count]')!.textContent = on ? 'Esc' : `${pad(n)} / ${pad(this.data.chapters.length - 1)}`;
    this.root.querySelector('[data-count-title]')!.textContent = on ? 'Close' : this.data.chapters[n].title;
    this.root.querySelector('[data-overview-toggle]')!.setAttribute('aria-expanded', String(on));
  }

  schedule(): void {
    if (!this.raf && this.spatil && !document.hidden) this.raf = requestAnimationFrame((now) => this.frame(now));
  }

  private frame(now: number): void {
    this.raf = 0;
    const s = this.spatil;
    if (!s) return;
    const moving = s.frame(now);
    this.apply();
    if (this.onFrame.length) {
      const a = s.panes();
      for (const f of this.onFrame) f(a, now);
    }
    if (moving) this.schedule();
    else for (const f of this.onRest) f();
  }

  /** Brings pane `i` to the front, at a size its text can be read. */
  present(i: number): void {
    const s = this.spatil;
    if (!s || i < 0) return;
    if (s.minimized(i)) s.restore(i);
    this.els[i].hidden = false;
    s.set_hidden(i, false);
    s.present(i);
    this.schedule();
  }

  /** A pane that only shows while it is presented goes out of sight again once it has left. */
  private shelve(i: number, after: number): void {
    setTimeout(() => {
      if (!this.spatil || this.spatil.presented() === i) return;
      this.els[i].hidden = true;
      this.spatil.set_hidden(i, true);
      this.schedule();
    }, after);
  }

  /** Assigns every pane the matrix the wasm computed from the canvas's own camera. */
  private apply(): void {
    const s = this.spatil!;
    const a = s.panes();
    const top = s.presented();
    if (top !== this.presented) {
      const before = this.els[this.presented];
      before?.classList.remove('presented');
      if (before?.dataset.key === 'shelf') this.shelve(this.presented, top < 0 ? 0 : LEAVE_MS);
      this.els[top]?.classList.add('presented');
      this.presented = top;
      this.root.toggleAttribute('data-presenting', top >= 0);
    }
    for (let i = 0; i < this.els.length; i++) {
      const el = this.els[i];
      const o = i * STRIDE;
      const opacity = a[o + 16];
      const show = a[o + 18] > 0 && opacity > 0.004;
      el.style.visibility = show ? 'visible' : 'hidden';
      if (!show) continue;
      el.style.transform = `matrix3d(${a.subarray(o, o + 16).join(',')})`;
      el.style.opacity = opacity >= 0.999 ? '' : opacity.toFixed(3);
      el.style.zIndex = String(i === top ? 99999 : Math.max(1, Math.round(60000 - a[o + 17] * 600)));
    }
    const dim = s.dim();
    this.dimmer.hidden = dim <= 0.001;
    this.dimmer.style.opacity = dim.toFixed(3);
    this.root.style.setProperty('--reveal', s.reveal().toFixed(3));
    this.root.toggleAttribute('data-aether', s.aether() > 0.5);
    this.root.toggleAttribute('data-revealed', s.reveal() > 0.98 && this.track.t < 1.3);
  }

  /** Night light over the whole page: Spatil's own multiplier, as a colour the page is multiplied by. */
  nightLight(kelvin: number): void {
    const m = this.mod?.night_light(kelvin);
    if (!m) return;
    // The multiplier is for linear light, and the browser blends in sRGB.
    const srgb = [...m].map((v) => Math.round(255 * Math.min(1, v) ** (1 / 2.2)));
    const veil = this.root.querySelector<HTMLElement>('[data-night-veil]')!;
    veil.style.backgroundColor = `rgb(${srgb.join(' ')})`;
    veil.toggleAttribute('data-on', kelvin < 6500);
    for (const f of this.onNight) f(kelvin < 6500);
  }

  pose(): Pose {
    return this.track.pose();
  }
}
