// Chapter 5's settings pane: each control writes a line of spatil.toml, and the world and the
// orb read that file as Spatil does, so a change shows at once.
import type { Landing } from './live';

const html = document.documentElement;

export function wireSettings(l: Landing): void {
  const s = l.spatil!;
  const host = l.familiar!;
  const signal = l.ac.signal;
  const i = l.els.findIndex((el) => el.dataset.key === 'settings-window');
  const pane = l.els[i];
  if (!pane) return;
  const line = pane.querySelector<HTMLElement>('[data-toml]')!;
  const swatches = pane.querySelector<HTMLElement>('[data-swatches]')!;
  /** What differs from Spatil's defaults, by section and key. */
  const written = new Map<string, string>();

  const toml = () => {
    const sections = new Map<string, string[]>();
    for (const [path, value] of written) {
      const dot = path.lastIndexOf('.');
      const section = path.slice(0, dot);
      sections.set(section, [...(sections.get(section) ?? []), `${path.slice(dot + 1)} = ${value}`]);
    }
    return [...sections].map(([name, lines]) => `[${name}]\n${lines.join('\n')}`).join('\n\n');
  };
  const apply = () => {
    const text = toml();
    // The scene is the page's own switch, which reading a file would turn back.
    const scene = `[scene_graph]\nmode = "${s.is_aether() ? 'aether' : 'strata'}"\n\n`;
    const error = s.apply_config(scene + text) || host.configure(text);
    if (error) line.textContent = error;
    l.schedule();
  };
  const write = (path: string, value: string) => {
    written.set(path, value);
    const dot = path.lastIndexOf('.');
    line.textContent = `[${path.slice(0, dot)}]  ${path.slice(dot + 1)} = ${value}`;
    apply();
  };
  const accent = (hex: string | null) => {
    if (hex) html.style.setProperty('--accent', hex);
    else html.style.removeProperty('--accent');
    for (const b of swatches.children) b.setAttribute('aria-pressed', String((b as HTMLElement).dataset.hex === (hex ?? '#4A90E2')));
  };

  for (const [name, hex] of JSON.parse(l.mod!.accents()) as [string, string][]) {
    const b = document.createElement('button');
    b.type = 'button';
    b.dataset.hex = hex;
    b.ariaLabel = name;
    b.title = name;
    b.style.background = hex;
    b.addEventListener('click', () => {
      accent(hex);
      write('shell.familiar_accent', `"${hex}"`);
    }, { signal });
    swatches.append(b);
  }
  accent(null);
  const clocks = [...pane.querySelectorAll<HTMLButtonElement>('[data-clock]')];
  const clock = (kind: string) => clocks.forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.clock === kind)));
  for (const b of clocks) {
    b.addEventListener('click', () => {
      clock(b.dataset.clock!);
      write('shell.familiar_clock', `"${b.dataset.clock}"`);
    }, { signal });
  }
  const ranges = [...pane.querySelectorAll<HTMLInputElement>('[data-set]')];
  for (const r of ranges) {
    r.addEventListener('input', () => write(r.dataset.set!, Number(r.value).toFixed(Number(r.dataset.digits))), { signal });
    // The spring shows in a pane that moves.
    if (r.dataset.set === 'animation.spring_stiffness') r.addEventListener('change', () => nudge(), { signal });
  }
  const nudge = () => {
    s.frame_pane(i);
    setTimeout(() => (s.unframe(), l.schedule()), 420);
    l.schedule();
  };
  const reset = () => {
    written.clear();
    accent(null);
    clock('analog');
    for (const r of ranges) r.value = r.defaultValue;
    line.textContent = 'spatil.toml, as it ships';
    apply();
  };

  const show = (on: boolean) => {
    pane.hidden = !on;
    s.set_hidden(i, !on);
    l.schedule();
  };
  pane.querySelector('[data-settings-reset]')!.addEventListener('click', reset, { signal });
  pane.querySelector('[data-settings-close]')!.addEventListener('click', () => show(false), { signal });
  l.els.find((el) => el.dataset.slug === 'settings-app')?.querySelector('[data-settings-open]')?.addEventListener('click', () => show(pane.hidden !== false), { signal });
  host.onEvent.push((e) => e.kind === 'settings' && show(true));
  l.onChapter.push(() => !pane.hidden && show(false));
  signal.addEventListener('abort', () => html.style.removeProperty('--accent'));
}
