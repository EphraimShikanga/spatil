import config from './ref/config.json';
import keybindings from './ref/keybindings.json';
import ipc from './ref/ipc.json';
import protocols from './ref/protocols.json';

export interface Block {
  kind: 'p' | 'pre';
  text: string;
}
export interface ConfigKey {
  name: string;
  value: string;
  type: string;
  optional: boolean;
  summary: string;
  description: Block[];
}
export interface ConfigSection {
  name: string;
  /** `[[name]]`: one entry per item. */
  array?: boolean;
  commented: boolean;
  description: Block[];
  keys: ConfigKey[];
}

export const configRef = config as { source: string; intro: Block[]; sections: ConfigSection[] };
export const keysRef = keybindings as {
  source: string;
  syntax: Block[];
  actions: { names: string[]; description: string }[];
  notes: Block[];
  bindings: { combo: string; action: string; note: string; commented: boolean; builtin: boolean; lead: Block[] }[];
  builtin_only: { combo: string; action: string }[];
};

export interface IpcCommand {
  name: string;
  aliases: string[];
  summary: string;
  window: string | null;
  args: string | null;
  text: string | null;
  lines: string | null;
  reply: string | null;
  example: string;
  json: Record<string, unknown>;
}
export const ipcRef = ipc as {
  source: string;
  groups: { name: string; commands: IpcCommand[] }[];
  events: { name: string; summary: string; carries: string }[];
};
export const protocolsRef = protocols as { source: string; protocols: { globals: string[]; group: string; does: string }[] };

const escape = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');

/** Escapes text and turns `code` into <code>. */
export function inline(text: string): string {
  return escape(text).replace(/`([^`]+)`/g, '<code>$1</code>');
}

export const anchor = (section: string, key?: string) => (key ? `${section}.${key}` : section || 'top-level');

/** `scene_graph.strata.window_pitch` or `night_light` (a whole section); fails the build if it's gone. */
export function lookup(path: string): { section: ConfigSection; key?: ConfigKey } {
  const whole = configRef.sections.find((s) => s.name === path);
  if (whole) return { section: whole };
  const dot = path.lastIndexOf('.');
  const section = configRef.sections.find((s) => s.name === path.slice(0, dot));
  const key = section?.keys.find((k) => k.name === path.slice(dot + 1));
  if (!section || !key) throw new Error(`no config key ${path} in assets/spatil.toml`);
  return { section, key };
}
