// The landing's world, built from features.toml: where every pane stands, chapter by chapter.
// Lengths are world units (1000 design px); the W1 frames' scene rules, converted.
import { chapters, features, STATUS_ORDER, type Chapter, type Feature, type Status } from '../data/features';

export type PaneKind = 'feature' | 'app' | 'shot' | 'lead' | 'dialog' | 'console' | 'config' | 'terminal' | 'pass' | 'label';

export interface Reveal {
  offset?: [number, number, number];
  recline?: boolean;
  yaw?: number;
  fade?: [number, number];
  land?: boolean;
}

export interface WorldPane {
  kind: PaneKind;
  chapter: number;
  title: string;
  status: Status;
  w: number;
  h: number;
  pos: [number, number, number];
  pitch?: number;
  yaw?: number;
  pivot?: [number, number];
  shadow?: boolean;
  reveal?: Reveal;
  hidden?: boolean;
  feature?: Feature;
  /** The front row and the touched pane show their summary. */
  front?: boolean;
  focus?: boolean;
  small?: boolean;
  /** A pass pane's toggle, or a label's chapter slug. */
  key?: string;
}

export interface ChapterPlace {
  n: number;
  slug: string;
  title: string;
  /** The chapter's origin on the floor. */
  x: number;
  z: number;
  /** The front row's extent in x, which a phone's camera frames. */
  front: [number, number];
}

/** The track snakes over the floor in rows of five chapters, 6 units apart and rows 7 apart. */
export const SPACING = 6;
const ROW = 7;
const COLUMNS = 5;

export function origin(n: number): [number, number] {
  const row = Math.floor(n / COLUMNS);
  const col = row % 2 ? COLUMNS - 1 - (n % COLUMNS) : n % COLUMNS;
  return [col * SPACING, -row * ROW];
}
const P = 1500;
const VX = 720;
const FLOOR_Y = 724;

/** The W1 frames' `scene.wx`: the world x (design px) that a screen x reaches at depth `z`. */
const wx = (sx: number, z: number) => VX + ((sx - VX) * (P - z)) / P;
const u = (px: number) => Math.round(px) / 1000;

interface Slot {
  x: number;
  z: number;
  w: number;
  h: number;
  front: boolean;
}

interface LayoutOptions {
  rx0?: number;
  rx1?: number;
  w?: number;
  h?: number;
  gap?: number;
  rowStep?: number;
  bandGap?: number;
  start?: number;
  maxFront?: number;
  skip?: Set<string>;
  focus?: string;
}

/** Works in front, ideas furthest back; the touched pane in the middle of the front row. */
function layoutFeatures(feats: Feature[], o: LayoutOptions = {}): Map<string, Slot> {
  const { rx0 = 660, rx1 = 1420, w = 230, h = 160, gap = 34, rowStep = 300, bandGap = 360, start = 0, maxFront = 3, skip = new Set(), focus } = o;
  const placed = new Map<string, Slot>();
  let z = start;
  let first = true;
  for (const s of STATUS_ORDER) {
    const items = feats.filter((f) => f.status === s && !skip.has(f.slug)).sort((a, b) => Number(b.slug === focus) - Number(a.slug === focus));
    if (!items.length) continue;
    let i = 0;
    let row = 0;
    while (i < items.length) {
      const x0 = wx(rx0, z);
      const x1 = wx(rx1, z);
      let cap = Math.max(1, Math.floor((x1 - x0 + gap) / (w + gap)));
      if (first) cap = Math.min(cap, maxFront);
      const n = Math.min(cap, items.length - i);
      const rowItems = items.slice(i, i + n);
      const fi = rowItems.findIndex((f) => f.slug === focus);
      if (fi >= 0) {
        const [hero] = rowItems.splice(fi, 1);
        rowItems.splice(Math.floor(n / 2), 0, hero);
      }
      const span = n * w + (n - 1) * gap;
      const room = Math.max(0, x1 - x0 - span);
      const offset = (row % 2 ? 0.5 : -0.5) * Math.min(room, (w + gap) * 0.5);
      const left = (x0 + x1) / 2 - span / 2 + offset;
      rowItems.forEach((f, k) => placed.set(f.slug, { x: left + k * (w + gap) + w / 2, z, w, h, front: first }));
      i += n;
      row++;
      first = false;
      if (i < items.length) z -= rowStep;
    }
    z -= bandGap + rowStep * 0.5;
  }
  return placed;
}

/** Per chapter, the W1 layout's options; chapters not named here use the defaults. */
const OPTIONS: Record<string, LayoutOptions> = {
  space: { focus: 'throw' },
  focus: { rx0: 690, rx1: 1400, focus: 'window-states' },
  find: { w: 290, h: 190, focus: 'window-switching' },
  shape: { w: 290, h: 190, focus: 'aether' },
  familiar: { rx0: 640, rx1: 1010, w: 200, h: 136, rowStep: 260, bandGap: 300, maxFront: 2, focus: 'orb' },
  hear: { rx0: 1200, rx1: 1420, w: 200, h: 136, start: -1500 },
  others: { rx0: 690, rx1: 1400, w: 210, h: 144, focus: 'layer-shell' },
  glass: { rx0: 640, rx1: 1420, w: 200, h: 120, start: -2400, skip: new Set(['renderer']) },
  script: { rx0: 1180, rx1: 1420, start: -700, w: 200, h: 136, skip: new Set(['ipc']) },
  get: { w: 290, h: 190, start: -900, skip: new Set(['nested']) },
};

/** The touched feature of each chapter, whose `touch` line the copy card shows. */
export const FOCUS: Record<string, string> = {
  space: 'throw',
  focus: 'window-states',
  find: 'window-switching',
  shape: 'aether',
  familiar: 'night-light',
  others: 'layer-shell',
  glass: 'renderer',
  script: 'ipc',
  get: 'nested',
};

/** Features that aren't built yet but can be tried on the page: what their pane offers. */
export const PREVIEW: Record<string, 'try' | 'hold' | 'map' | 'bend' | 'overview' | 'scrub' | 'places' | 'fps'> = {
  'depth-of-field': 'try',
  'x-ray-peek': 'hold',
  'tidy-desk': 'try',
  overview: 'overview',
  minimap: 'map',
  'curved-walls': 'bend',
  constellations: 'try',
  'world-undo': 'try',
  timeline: 'scrub',
  places: 'places',
  'session-restore': 'try',
  'render-on-demand': 'fps',
  idle: 'try',
  'bug-bundles': 'try',
  'input-replay': 'try',
  'scene-inspector': 'try',
  'spatial-audio': 'try',
};

/** What a preview's own button says before it is pressed, where "Try it" would say too little. */
export const TRY_LABEL: Record<string, string> = {
  'world-undo': 'Undo (Ctrl+Z)',
  timeline: 'Rewind',
  places: 'Save this place',
  'session-restore': 'Forget my arrangement',
  idle: 'Try it, then keep still',
  'bug-bundles': 'Save a bundle (B)',
  'input-replay': 'Replay my last 30 seconds',
  'scene-inspector': 'Inspect a pane',
  'spatial-audio': 'Play',
};

/** Chapter 7's two loops: a pane each, nearer on the left and further back on the right. */
export const LOOPS = [
  { key: 'loop-a', title: 'Loop A', copy: 'A plucked loop. Drag me left, right or back.', x: 815, z: 0, w: 225, h: 145 },
  { key: 'loop-b', title: 'Loop B', copy: 'A soft pulse. Drag me left, right or back.', x: 1115, z: -600, w: 200, h: 130 },
];

export const PASSES: { key: string; name: string; toggle?: boolean }[] = [
  { key: 'buffers', name: 'Client buffers' },
  { key: 'import', name: 'Import: shm and dmabuf' },
  { key: 'scene', name: 'Scene graph' },
  { key: 'shadows', name: 'Shadow map', toggle: true },
  { key: 'grid', name: 'Grid and backdrop', toggle: true },
  { key: 'windows', name: 'Windows', toggle: true },
  { key: 'hud', name: 'HUD', toggle: true },
  { key: 'night', name: 'Night light', toggle: true },
  { key: 'cursor', name: 'Cursor', toggle: true },
];

/** A W1 `scene.place` box (x the centre, `bottom` the screen y of its foot, design px) as a pane. */
function place(x: number, z: number, w: number, h: number, bottom = FLOOR_Y): Pick<WorldPane, 'pos' | 'w' | 'h'> {
  return { pos: [u(x - VX), u(FLOOR_Y - bottom), u(z)], w: u(w), h: u(h) };
}

function chapterPanes(ch: Chapter, [ox, oz]: [number, number]): WorldPane[] {
  const feats = features.filter((f) => f.chapter === ch.slug);
  const o = OPTIONS[ch.slug] ?? (feats.length <= 4 ? { w: 290, h: 190 } : {});
  const slots = layoutFeatures(feats, o);
  const out: WorldPane[] = [];
  const shift = (p: Pick<WorldPane, 'pos' | 'w' | 'h'>) => ({ ...p, pos: [p.pos[0] + ox, p.pos[1], p.pos[2] + oz] as [number, number, number] });
  for (const f of feats) {
    const s = slots.get(f.slug);
    if (!s) continue;
    const lift = ch.slug === 'space' && f.slug === 'throw' ? 34 : 0;
    out.push({
      kind: 'feature',
      chapter: ch.n,
      title: f.name,
      status: f.status,
      feature: f,
      ...shift(place(s.x, s.z, s.w, s.h, FLOOR_Y - lift)),
      front: s.front || f.slug === o.focus,
      focus: f.slug === o.focus,
      small: s.w <= 200 && !s.front,
    });
  }
  const panel = (kind: PaneKind, title: string, box: Pick<WorldPane, 'pos' | 'w' | 'h'>, extra: Partial<WorldPane> = {}): WorldPane => ({
    kind,
    chapter: ch.n,
    title,
    status: 'works',
    ...shift(box),
    ...extra,
  });
  if (ch.slug === 'focus') {
    const host = out.find((p) => p.feature?.slug === 'window-states');
    if (host) {
      out.push({
        kind: 'dialog',
        chapter: ch.n,
        title: 'Window states',
        status: 'works',
        w: 0.17,
        h: 0.1,
        pos: [host.pos[0] + host.w * 0.42, host.pos[1] + host.h * 0.55, host.pos[2] + 0.02],
        hidden: true,
        shadow: false,
      });
    }
  }
  if (ch.slug === 'glass') {
    PASSES.forEach((pass, i) => {
      out.push(panel('pass', pass.name, place(700 + i * 52, -1100 + i * 125, 330, 200, 650 - i * 8), { yaw: -16, key: pass.key, shadow: false }));
    });
  }
  if (ch.slug === 'hear') {
    for (const loop of LOOPS) out.push(panel('app', loop.title, place(loop.x, loop.z, loop.w, loop.h), { key: loop.key, front: true }));
  }
  if (ch.slug === 'script') {
    out.push(panel('console', 'Console', place(885, 0, 390, 330, 520), { shadow: true }));
    out.push(panel('config', 'spatil.toml', place(1255, -0.001, 320, 330, 520), { shadow: true }));
  }
  if (ch.slug === 'get') {
    out.push(panel('terminal', 'Try it nested', place(1020, 0, 640, 330, 580), { shadow: true }));
  }
  return out;
}

/** Chapter 0: the flat page's screenshot and headline, measured on the page and handed to the world. */
function flatPanes(): WorldPane[] {
  const apps: [number, number, string][] = [
    [-420, -1700, 'Notes'],
    [1880, -1500, 'Mail'],
    [1420, -2700, 'Music'],
    [140, -3000, 'Browser'],
  ];
  return [
    { kind: 'shot', chapter: 0, title: 'A Spatil desktop', status: 'works', w: 1.2, h: 0.44, pos: [0, 0, 0], reveal: { offset: [0.15, 0, -0.52], recline: true, land: true }, shadow: true },
    { kind: 'lead', chapter: 0, title: chapters[0].line, status: 'works', w: 1, h: 0.25, pos: [0, 0, 0], pivot: [-0.5, 0], reveal: { offset: [-0.03, 0.02, -0.26], yaw: 16 }, shadow: false },
    ...apps.map(([x, z, title]): WorldPane => ({ kind: 'app', chapter: 0, title, status: 'works', ...place(x, z, 420, 280), reveal: { fade: [0.4, 1] } })),
  ];
}

function labelPanes(places: ChapterPlace[]): WorldPane[] {
  return places.map((c) => ({ kind: 'label', chapter: c.n, title: c.title, status: 'works', w: 0.2, h: 0.05, pos: [c.x + 0.4, 0, c.z + 0.5], pivot: [0, 0], hidden: true, shadow: false, key: c.slug }));
}

export interface World {
  panes: WorldPane[];
  chapters: ChapterPlace[];
}

export function buildWorld(): World {
  const panes: WorldPane[] = [...flatPanes()];
  const places: ChapterPlace[] = [];
  for (const ch of chapters) {
    const [ox, oz] = origin(ch.n);
    const own = ch.n === 0 ? [] : chapterPanes(ch, [ox, oz]);
    panes.push(...own);
    // A phone frames the chapter's panel when it has one, else its front row.
    const panel = own.filter((p) => ['console', 'terminal'].includes(p.kind));
    const front = panel.length ? panel : own.filter((p) => p.front || p.kind !== 'feature');
    const xs = front.length ? front.flatMap((p) => [p.pos[0] - p.w / 2, p.pos[0] + p.w / 2]) : [ox - 0.6, ox + 0.6];
    places.push({ n: ch.n, slug: ch.slug, title: ch.title, x: ox, z: oz, front: [Math.min(...xs), Math.max(...xs)] });
  }
  panes.push(...labelPanes(places));
  return { panes, chapters: places };
}

/** What the wasm reads: the panes without their page-only fields. */
export function wasmSpecs(world: World) {
  return world.panes.map((p) => ({
    title: p.title,
    w: p.w,
    h: p.h,
    pos: p.pos,
    pitch: p.pitch ?? 0,
    yaw: p.yaw ?? 0,
    pivot: p.pivot ?? [0, -0.5],
    status: p.status,
    shadow: p.shadow,
    reveal: p.reveal,
    hidden: p.hidden ?? false,
    chapter: p.chapter,
  }));
}
