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
}

const data = parse(source) as unknown as {
  chapter: Chapter[];
  feature: Feature[];
};

export const chapters: Chapter[] = [...data.chapter].sort((a, b) => a.n - b.n);
export const features: Feature[] = data.feature;

export const STATUS_ORDER: Status[] = ['works', 'designed', 'planned', 'idea'];
/** The working features a docs page covers, in features.toml order. */
export function featuresFor(page: string): Feature[] {
  return features.filter((f) => f.status === 'works' && f.docs === page);
}
