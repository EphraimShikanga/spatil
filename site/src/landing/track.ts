// The camera track: scroll position to a pose, the chapter in view, its card, the counter and the fragment.
import type { ChapterPlace } from './layout';

export type Pose = [number, number, number, number, number, number, number];

/** The W1 frames' camera: CSS perspective 1500 px over a 900 px frame, horizon 240 px down. */
const DESK_TAN = 450 / 1500;
const DESK_SHIFT = 1 - (2 * 240) / 900;
const DESK_EYE_Y = 0.484;
const REVEAL_EYE_Y = 0.572;
const POSTER_SHIFT = 1 - (2 * 380) / 900;
const DIST = 1.5;
const PHONE = 860;
/** Each stop holds for this much of the scroll around it, and travels in the rest. */
const HOLD = 0.6;

const deg = (r: number) => (r * 180) / Math.PI;
const smooth = (t: number) => {
  const x = Math.min(1, Math.max(0, t));
  return x < 0.5 ? 2 * x * x : 1 - (-2 * x + 2) ** 2 / 2;
};

export function isPhone(): boolean {
  return innerWidth < PHONE;
}

export class Track {
  stops: Pose[] = [];
  /** The poster's camera: from it, the flat page's boxes project onto where CSS put them. */
  poster: Pose = [0, 0.432, DIST, 0, 0, POSTER_SHIFT, deg(2 * Math.atan(DESK_TAN))];
  t = 0;
  chapter = -1;
  overview = false;

  constructor(readonly chapters: ChapterPlace[]) {
    this.build();
  }

  aspect(): number {
    return innerWidth / Math.max(1, innerHeight);
  }

  deskFovy(): number {
    return deg(2 * Math.atan(DESK_TAN * Math.max(1, 1.6 / this.aspect())));
  }

  chapterPose(c: ChapterPlace): Pose {
    if (!isPhone()) return [c.x, DESK_EYE_Y, c.z + DIST, 0, 0, DESK_SHIFT, this.deskFovy()];
    const fovy = 50;
    const half = (c.front[1] - c.front[0]) / 2 + 0.05;
    const d = Math.max(0.9, half / (Math.tan((fovy / 2) * (Math.PI / 180)) * this.aspect() * 0.9));
    return [(c.front[0] + c.front[1]) / 2, 0.16, c.z + d, 0, 0, -0.42, fovy];
  }

  /** Measures the poster's screenshot so its foot stands on the floor from the first frame. */
  fitPoster(shotBottom: number): void {
    const fovy = this.deskFovy();
    const f = 1 / Math.tan((fovy / 2) * (Math.PI / 180));
    const ndc = 1 - (2 * shotBottom) / innerHeight;
    this.poster = [0, Math.max(0.05, ((POSTER_SHIFT - ndc) * DIST) / f), DIST, 0, 0, POSTER_SHIFT, fovy];
    this.build();
  }

  build(): void {
    const reveal: Pose = isPhone() ? this.chapterPose({ ...this.chapters[0], front: [-0.5, 0.9] }) : [0, REVEAL_EYE_Y, DIST, 0, 0, DESK_SHIFT, this.deskFovy()];
    this.stops = [this.poster, reveal, ...this.chapters.slice(1).map((c) => this.chapterPose(c))];
  }

  /** High over the track, looking down on all of it: the nearest row at the bottom, the farthest at the top. */
  overviewPose(): Pose {
    const rad = (d: number) => (d * Math.PI) / 180;
    const [pitch, fovy] = [58, 44];
    const [lo, hi] = [rad(pitch - fovy / 2), rad(pitch + fovy / 2)];
    const xs = this.chapters.map((c) => c.x);
    const zs = this.chapters.map((c) => c.z);
    const [near, far] = [Math.max(...zs) + 1.2, Math.min(...zs) - 3];
    const half = (Math.max(...xs) - Math.min(...xs)) / 2 + 2.5;
    const across = Math.atan(Math.tan(rad(fovy / 2)) * this.aspect());
    const h = Math.max((near - far) / (1 / Math.tan(lo) - 1 / Math.tan(hi)), (half / Math.tan(across)) * Math.sin(hi));
    const z = (near + h / Math.tan(hi) + far + h / Math.tan(lo)) / 2;
    return [(Math.min(...xs) + Math.max(...xs)) / 2 + 0.6, h, z, pitch, 0, 0, fovy];
  }

  /** The scroll position in stops; stop 0 is the poster, 1 the reveal, 1 + n chapter n. */
  read(): void {
    this.t = Math.max(0, scrollY / Math.max(1, innerHeight));
  }

  pose(): Pose {
    if (this.overview) return this.overviewPose();
    const last = this.stops.length - 1;
    const k = Math.min(last - 1, Math.floor(this.t));
    const f = Math.min(1, this.t - k);
    const e = smooth((f - (1 - HOLD) / 2) / (1 - (1 - HOLD)));
    const [a, b] = [this.stops[k], this.stops[Math.min(last, k + 1)]];
    const p = a.map((v, i) => v + (b[i] - v) * e) as Pose;
    if (k >= 1) {
      // Between chapters the camera rises and pulls back a little, so the move reads as one shot.
      const arc = Math.sin(Math.PI * e);
      p[1] += 0.16 * arc;
      p[2] += 0.8 * arc;
    }
    return p;
  }

  /** The reveal's progress: the first stop of scroll. */
  reveal(): number {
    if (this.t >= 1) return 1;
    return smooth((this.t - (1 - HOLD) / 2) / HOLD);
  }

  /** The chapter in view, 0 for the flat page and its reveal. */
  current(): number {
    return Math.max(0, Math.min(this.chapters.length - 1, Math.round(this.t) - 1));
  }

  /** The scroll position that holds on chapter `n`. */
  scrollFor(n: number): number {
    return (n === 0 ? 0 : n + 1) * innerHeight;
  }
}
