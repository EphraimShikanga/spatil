// The windows the agent's sample request is about, and where each step of its plan puts them:
// world units from the chapter's origin.
export type Spot = [number, number, number];

export interface CastWindow {
  key: string;
  title: string;
  w: number;
  h: number;
  home: Spot;
}

export const CAST: CastWindow[] = [
  { key: 'agent-kitty', title: 'kitty', w: 0.19, h: 0.128, home: [0.2, 0, -0.06] },
  { key: 'agent-firefox', title: 'Firefox', w: 0.19, h: 0.128, home: [0.36, 0, -0.52] },
  { key: 'agent-code', title: 'Code — orb.wgsl', w: 0.25, h: 0.16, home: [0.16, 0, -1.5] },
];

/** Per step of the plan, the windows it moves. */
export const MOVES: [key: string, to: Spot][][] = [
  [
    ['agent-kitty', [0.026, 0, -0.06]],
    ['agent-firefox', [0.234, 0, -0.06]],
  ],
  [
    ['agent-kitty', [0.026, 0, -1]],
    ['agent-firefox', [0.234, 0, -1]],
  ],
  [['agent-code', [0.164, 0, -0.04]]],
];
