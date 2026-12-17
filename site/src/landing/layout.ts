// The landing's world, built from features.toml: where every pane stands, chapter by chapter.
// Lengths are world units (1000 design px); positions come from a 1440 × 900 frame.
import { CAST } from './cast';
import { chapters, features, STATUS_ORDER, type Chapter, type Feature, type Status } from '../data/features';

export type PaneKind = 'feature' | 'app' | 'shot' | 'lead' | 'dialog' | 'console' | 'terminal' | 'links' | 'pass' | 'chapter' | 'far';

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
  /** A pass pane's toggle, or a chapter's slug on the overview. */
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

/** The world x (design px) that a screen x reaches at depth `z`. */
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

/** Per chapter, the layout's options; chapters not named here use the defaults. */
const OPTIONS: Record<string, LayoutOptions> = {
  space: { focus: 'throw' },
  focus: { rx0: 690, rx1: 1400, focus: 'window-states' },
  find: { w: 290, h: 190, focus: 'window-switching' },
  shape: { w: 290, h: 190, focus: 'aether' },
  familiar: { rx0: 640, rx1: 1010, w: 200, h: 136, rowStep: 260, bandGap: 300, maxFront: 2, focus: 'orb' },
  ask: { rx0: 640, rx1: 1010, w: 210, h: 146, start: -200, skip: new Set(['agent']) },
  hear: { skip: new Set(['spatial-audio']) },
  others: { rx0: 690, rx1: 1400, w: 210, h: 144, focus: 'layer-shell' },
  glass: { rx0: 640, rx1: 1420, w: 200, h: 120, start: -2400, skip: new Set(['renderer']) },
  script: { rx0: 1180, rx1: 1420, start: -300, w: 200, h: 136, skip: new Set(['ipc']) },
  get: { skip: new Set(['nested']) },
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
export const PREVIEW: Record<string, 'try' | 'hold' | 'map' | 'bend' | 'overview' | 'places' | 'fps'> = {
  'depth-of-field': 'try',
  'x-ray-peek': 'hold',
  'tidy-desk': 'try',
  overview: 'overview',
  minimap: 'map',
  'curved-walls': 'bend',
  constellations: 'try',
  'world-undo': 'try',
  timeline: 'try',
  places: 'places',
  'session-restore': 'try',
  'render-on-demand': 'fps',
  idle: 'try',
  'bug-bundles': 'try',
  'input-replay': 'try',
  'scene-inspector': 'try',
  'notifications-in-place': 'try',
  'capture-panel': 'try',
  agent: 'try',
  'clipboard-history': 'try',
  'kept-awake': 'try',
  'spatil-lock': 'try',
  'spatil-portal': 'try',
  'direct-scanout': 'try',
  glass: 'try',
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
  'notifications-in-place': 'Notify from a pane',
  'capture-panel': 'Open the panel',
  'clipboard-history': 'Ask for a link',
  'kept-awake': 'Play the video',
  'spatil-portal': 'Share something',
  'direct-scanout': 'Go fullscreen',
  glass: 'Frost the panes',
};

/** Chapter 7's two loops: a pane each, nearer on the left and further back on the right. */
export const LOOPS = [
  { key: 'loop-a', title: 'Loop A · left', copy: 'Nearer, on the left: louder in your left ear.', x: 820, z: -40, w: 230, h: 150 },
  { key: 'loop-b', title: 'Loop B · far right', copy: 'Further back and to the right: quieter, in your right ear.', x: 1300, z: -700, w: 230, h: 150 },
];

/**
 * Tidewater's windows, where the design shows them: `rect` is the pane on the 1440 × 900
 * frame (left, top, right, bottom), `z` its depth and `yaw` its turn, so the pane lands there.
 */
export const TIDEWATER = [
  { key: 'tw-code', title: 'spatil — src/renderer/world.rs', rect: [318, 268, 628, 485], z: -350, yaw: 22, size: [413, 267] },
  { key: 'tw-kitty', title: 'kitty — ~/spatil', rect: [712, 325, 995, 520], z: -300, yaw: 0, size: [340, 219] },
  { key: 'tw-tide', title: 'Tide tables — zen', rect: [1000, 265, 1302, 467], z: -200, yaw: -22, size: [364, 255] },
  { key: 'tw-music', title: 'Now playing', rect: [970, 527, 1197, 603], z: -15, yaw: -7, size: [231, 75] },
] as const;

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

/** A design box (x the centre, `bottom` the screen y of its foot, design px) as a pane. */
function place(x: number, z: number, w: number, h: number, bottom = FLOOR_Y): Pick<WorldPane, 'pos' | 'w' | 'h'> {
  return { pos: [u(x - VX), u(FLOOR_Y - bottom), u(z)], w: u(w), h: u(h) };
}

const VY = 240;
/** A pane of size `w` × `h` at depth `z` whose foot's centre lands at (`sx`, `sy`) on the 1440 × 900 frame. */
function onScreen(sx: number, sy: number, z: number, w: number, h: number): Pick<WorldPane, 'pos' | 'w' | 'h'> {
  const s = P / (P - z);
  return place(VX + (sx - VX) / s, z, w, h, VY + (sy - VY) / s);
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
    const states = out.find((p) => p.feature?.slug === 'window-states');
    const host = out.find((p) => p.feature?.slug === 'dialogs-and-popups');
    if (states && host) {
      // Presented, it is a 600 × 296 pane; at rest it stands in the row at half that.
      states.w = 0.3;
      states.h = 0.148;
      host.pos[0] = states.pos[0] - (states.w + host.w) / 2 - 0.034;
      out.push({
        kind: 'dialog',
        chapter: ch.n,
        title: 'Dialog',
        status: 'works',
        w: 0.2,
        h: 0.118,
        pos: [host.pos[0] + 0.012, host.pos[1] + host.h * 0.6, host.pos[2] + 0.06],
        hidden: true,
        shadow: false,
      });
    }
  }
  if (ch.slug === 'familiar') {
    const from = out.find((p) => p.feature?.slug === 'calendar');
    if (from) {
      const [x, , z] = from.pos;
      out.push({ ...panel('dialog', 'Calendar', place(0, 0, 206, 92), { key: 'notice', hidden: true, shadow: false }), pos: [x + 0.03, from.h + 0.012, z + 0.08] });
    }
    out.push(panel('app', 'Settings', place(826, 40, 350, 306), { key: 'settings-window', hidden: true }));
  }
  if (ch.slug === 'screens') {
    // The chapter's world is the two monitors, which aren't panes of this one.
    out.length = 0;
  }
  if (ch.slug === 'others') out.push(panel('app', 'Share', place(1040, 60, 400, 290, 545), { key: 'portal', hidden: true }));
  if (ch.slug === 'ask') {
    for (const w of CAST) out.push({ kind: 'app', chapter: ch.n, title: w.title, status: 'works', w: w.w, h: w.h, pos: [w.home[0] + ox, w.home[1], w.home[2] + oz], key: w.key, hidden: true });
  }
  if (ch.slug === 'glass') {
    PASSES.forEach((pass, i) => {
      out.push(panel('pass', pass.name, place(700 + i * 52, -1100 + i * 125, 330, 200, 650 - i * 8), { yaw: -16, key: pass.key, shadow: false }));
    });
  }
  if (ch.slug === 'hear') {
    for (const loop of LOOPS) out.push(panel('app', loop.title, place(loop.x, loop.z, loop.w, loop.h), { key: loop.key, status: 'designed', front: true }));
  }
  if (ch.slug === 'worlds') {
    // Tidewater: the world's own windows float over the water, the ideas far out
    // at the horizon (that frame's scene has its floor at 470 and its horizon at 262).
    out.length = 0;
    for (const t of TIDEWATER) {
      const [l, , r, b] = t.rect;
      out.push(panel('app', t.title, onScreen((l + r) / 2, b, t.z, t.size[0], t.size[1]), { key: t.key, yaw: t.yaw, shadow: false, front: true }));
    }
    feats.filter((f) => f.slug !== 'worlds').forEach((f, i) => {
      const z = -2200 - Math.floor(i / 4) * 700;
      const s = P / (P - z);
      const x = 560 + (i % 4) * 260 + (i > 3 ? 130 : 0);
      out.push({ kind: 'feature', chapter: ch.n, title: f.name, status: f.status, feature: f, ...shift(onScreen(VX + (x - VX) * s, 262 + (470 - 262) * s, z, 220, 140)), shadow: false, small: true });
    });
  }
  if (ch.slug === 'script') {
    // Window 3 comes third, so the console's `"window_id": 3` is the pane it names.
    out.splice(2, 0, panel('app', 'Window 3', place(900, -820, 250, 160), { key: 'window-3', front: true }));
    out.push(panel('console', 'Console', place(925, 0, 470, 256, 466), { shadow: false, focus: true }));
  }
  if (ch.slug === 'get') {
    out.push(panel('terminal', 'Try it nested', place(1020, 0, 640, 206, 436), { shadow: false, focus: true }));
    out.push(panel('links', 'Next', place(910, 0, 420, 40, 560), { shadow: false }));
    // Everything that doesn't work yet, small, out in the fog.
    const coming = features.filter((f) => f.status !== 'works');
    const far = layoutFeatures(coming, { rx0: 640, rx1: 1430, w: 160, h: 100, start: -1600, rowStep: 220, bandGap: 300 });
    for (const f of coming) {
      const s = far.get(f.slug)!;
      out.push({ kind: 'far', chapter: ch.n, title: f.name, status: f.status, feature: f, ...shift(place(s.x, s.z, s.w, s.h)), shadow: false, small: true });
    }
  }
  // A feature with no pane of its own waits out of sight, and comes forward when its name is picked.
  for (const f of feats) {
    if (out.some((p) => p.kind === 'feature' && p.feature?.slug === f.slug)) continue;
    out.push({ kind: 'feature', chapter: ch.n, title: f.name, status: f.status, feature: f, ...shift(place(1000, -1600, 290, 190)), shadow: false, hidden: true, key: 'shelf' });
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

/** The overview's windows, one for each chapter; the page seats them when it opens. */
function chapterWindows(places: ChapterPlace[]): WorldPane[] {
  return places.map((c) => ({ kind: 'chapter', chapter: c.n, title: c.title, status: 'works', w: 0.2, h: 0.125, pos: [c.x, 0, c.z], pivot: [0, 0], hidden: true, shadow: true, key: c.slug }));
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
    const front = panel.length ? panel : own.filter((p) => !(p.hidden && p.key) && (p.front || p.kind !== 'feature'));
    const xs = front.length ? front.flatMap((p) => [p.pos[0] - p.w / 2, p.pos[0] + p.w / 2]) : [ox - 0.6, ox + 0.6];
    places.push({ n: ch.n, slug: ch.slug, title: ch.title, x: ox, z: oz, front: [Math.min(...xs), Math.max(...xs)] });
  }
  panes.push(...chapterWindows(places));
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
