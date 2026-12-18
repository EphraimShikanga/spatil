// The config keys whose effect can be shown, and the control that changes them in the reference.
export type Control =
  | { kind: 'color' }
  | { kind: 'range'; min: number; max: number; step: number }
  | { kind: 'choice'; choices: string[] };

export type Picture = 'orb' | 'corner' | 'strata' | 'aether' | 'focus' | 'present' | 'spotlight' | 'night';

export interface Preview {
  picture: Picture;
  control: Control;
}

const color = { kind: 'color' } as const;
const range = (min: number, max: number, step: number) => ({ kind: 'range', min, max, step }) as const;

export const PREVIEWS: Record<string, Preview> = {
  'scene_graph.strata.grid_color': { picture: 'strata', control: color },
  'scene_graph.strata.void_color': { picture: 'strata', control: color },
  'scene_graph.strata.grid_spacing': { picture: 'strata', control: range(0.05, 0.6, 0.05) },
  'scene_graph.strata.fog_density': { picture: 'strata', control: range(0, 0.6, 0.01) },
  'scene_graph.aether.void_color': { picture: 'aether', control: color },
  'scene_graph.aether.particle_color': { picture: 'aether', control: color },
  'scene_graph.aether.particle_count': { picture: 'aether', control: range(0, 6000, 100) },
  'input.focus_border_color': { picture: 'focus', control: color },
  'input.focus_border_width': { picture: 'focus', control: range(0, 0.02, 0.001) },
  'input.backdrop_dim': { picture: 'present', control: range(0, 1, 0.05) },
  'input.backdrop_dim_color': { picture: 'present', control: color },
  'input.present_fill': { picture: 'present', control: range(0.3, 1, 0.05) },
  'shell.familiar_color': { picture: 'orb', control: color },
  'shell.familiar_accent': { picture: 'orb', control: color },
  'shell.familiar_size': { picture: 'orb', control: range(32, 96, 2) },
  'shell.familiar_clock': { picture: 'orb', control: { kind: 'choice', choices: ['analog', 'digital'] } },
  'shell.familiar_corner': {
    picture: 'corner',
    control: { kind: 'choice', choices: ['top_left', 'top_right', 'bottom_left', 'bottom_right'] },
  },
  'shell.familiar_margin': { picture: 'corner', control: range(0, 80, 2) },
  'shell.spotlight_fill': { picture: 'spotlight', control: range(0.3, 1, 0.05) },
  'night_light.temperature': { picture: 'night', control: range(1500, 6500, 100) },
};

/** A key's default as the control holds it: colours without quotes and alpha, strings unquoted. */
export function controlValue(value: string): string {
  const v = value.replace(/^"|"$/g, '');
  return /^#[0-9a-fA-F]{6}/.test(v) ? v.slice(0, 7).toLowerCase() : v;
}
