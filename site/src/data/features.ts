import { parse } from 'smol-toml';
import source from '../../features.toml?raw';

export type Status = 'works' | 'designed' | 'planned' | 'idea';

export interface Chapter {
  n: number;
  slug: string;
  title: string;
  line: string;
  body: string;
}

export interface Feature {
  slug: string;
  name: string;
  chapter: string;
  status: Status;
  summary: string;
  phase?: string;
  touch?: string;
  docs?: string;
  config?: string[];
  needs?: string;
  shipped?: Date;
}

export interface Phase {
  id: string;
  title: string;
  line: string;
}

export interface Step {
  until: Date;
  title: string;
  line: string;
  features: Feature[];
}

const data = parse(source) as unknown as {
  chapter: Chapter[];
  feature: Feature[];
  phase: Phase[];
  step: Omit<Step, 'features'>[];
};

export const chapters: Chapter[] = [...data.chapter].sort((a, b) => a.n - b.n);
export const features: Feature[] = data.feature;

export const STATUS_ORDER: Status[] = ['works', 'designed', 'planned', 'idea'];
/** The working features a docs page covers, in features.toml order. */
export function featuresFor(page: string): Feature[] {
  return features.filter((f) => f.status === 'works' && f.docs === page);
}

export const STATUS_NAME: Record<Status, string> = { works: 'Works', designed: 'Designed', planned: 'Planned', idea: 'Idea' };
export const phases: Phase[] = data.phase;
/** A phase's place on the roadmap's address: its title, as a fragment. */
export const phaseAnchor = (p: Phase) => p.title.toLowerCase().replace(/'/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
export const phaseOf = (f: Feature) => (f.status === 'works' ? undefined : phases.find((p) => p.id === f.phase?.[0]));
export const chapterOf = (f: Feature) => chapters.find((c) => c.slug === f.chapter)!;

/** The changelog, oldest first: each step with what shipped since the one before. */
export const steps: Step[] = data.step.map((s, i) => ({
  ...s,
  features: features.filter((f) => f.shipped && f.shipped <= s.until && (i === 0 || f.shipped > data.step[i - 1].until)),
}));

/** What a feature waits for, without the roadmap's step codes. */
export const needs = (f: Feature) => f.needs?.replace(/\s*\([A-I]\d(?:[-, ]+[A-I]\d)*\)/g, '');

const pages = Object.keys(import.meta.glob('../content/docs/**/*.mdx'));
/** A feature's docs page, once it is written. */
export const docsHref = (f: Feature) => (f.docs && pages.some((p) => p.endsWith(`/docs/${f.docs}.mdx`)) ? `/docs/${f.docs}/` : undefined);

export const day = (d: Date) => d.toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' });
