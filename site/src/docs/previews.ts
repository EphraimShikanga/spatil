// The config reference's previews: each visual key gets a control, and every picture that shows
// that key redraws from the same values.
type Values = Map<string, string>;

const num = (v: Values, k: string) => parseFloat(v.get(k) ?? '0');
const str = (v: Values, k: string) => v.get(k) ?? '';

// A blackbody's colour, normalised so 6500 K is white, after Tanner Helland's fit.
export function kelvin(k: number): [number, number, number] {
  const t = k / 100;
  const clamp = (x: number) => Math.max(0, Math.min(255, x));
  const r = t <= 66 ? 255 : clamp(329.7 * (t - 60) ** -0.1332);
  const g = t <= 66 ? clamp(99.47 * Math.log(t) - 161.12) : clamp(288.12 * (t - 60) ** -0.0755);
  const b = t >= 66 ? 255 : t <= 19 ? 0 : clamp(138.52 * Math.log(t - 10) - 305.04);
  const white = [255, 254.2, 250.1];
  return [r, g, b].map((c, i) => Math.round(Math.min(255, (c / white[i]) * 255))) as [number, number, number];
}

function orb(v: Values): string {
  const size = num(v, 'shell.orb_size');
  const body = str(v, 'shell.orb_color');
  const accent = str(v, 'shell.accent');
  const face =
    str(v, 'shell.orb_clock') === 'digital'
      ? `<text y="4.5" text-anchor="middle" font-size="13" font-weight="600" fill="#F3F5F8" font-family="var(--sans)">14:32</text>
         <circle cy="12" r="1.4" fill="${accent}"/>`
      : `<polygon points="-1.4,0 -0.95,-14 0.95,-14 1.4,0" fill="#F3F5F8" transform="rotate(76)"/>
         <polygon points="-1.05,2.8 -0.65,-21.8 0.65,-21.8 1.05,2.8" fill="#F3F5F8" transform="rotate(192)"/>
         <line x1="0" y1="4" x2="0" y2="-24" stroke="${accent}" stroke-width="0.9" stroke-linecap="round" transform="rotate(300)"/>
         <circle r="2.1" fill="${accent}"/><circle r="0.75" fill="#0B0D10"/>`;
  return `<div class="stage"><svg viewBox="-30 -30 60 60" width="${size}" height="${size}">
    <circle r="28" fill="${body}"/><circle r="27" fill="none" stroke="rgba(255,255,255,0.1)" stroke-width="0.8"/>${face}</svg></div>`;
}

function corner(v: Values): string {
  const at = str(v, 'shell.orb_corner').split('_');
  const scale = 0.12;
  const m = Math.max(1, num(v, 'shell.orb_margin') * scale);
  const d = Math.max(4, num(v, 'shell.orb_size') * scale);
  const dot = `width:${d}px;height:${d}px;${at[0]}:${m}px;${at[1]}:${m}px;background:${str(v, 'shell.accent')}`;
  return `<div class="screen"><span class="dot" style="${dot}"></span></div>`;
}

function strata(v: Values): string {
  const grid = str(v, 'scene_graph.strata.grid_color');
  const space = Math.max(4, num(v, 'scene_graph.strata.grid_spacing') * 90);
  const fog = num(v, 'scene_graph.strata.fog_density');
  const voidColor = str(v, 'scene_graph.strata.void_color');
  const clear = Math.max(0, 100 - fog * 260);
  const lines = `repeating-linear-gradient(90deg, ${grid} 0 1px, transparent 1px ${space}px), repeating-linear-gradient(0deg, ${grid} 0 1px, transparent 1px ${space}px)`;
  return `<div class="floor" style="background:${voidColor}">
    <div class="plane" style="background-image:${lines}"></div>
    <div class="fog" style="background:linear-gradient(to top, transparent ${clear * 0.35}%, ${voidColor} ${clear * 0.35 + 30}%)"></div></div>`;
}

function aether(v: Values): string {
  return `<canvas class="sky" width="220" height="128" style="background:${str(v, 'scene_graph.aether.void_color')}"></canvas>`;
}

function paintSky(canvas: HTMLCanvasElement, v: Values) {
  const g = canvas.getContext('2d');
  if (!g) return;
  let seed = 7;
  const rand = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
  const n = Math.round((num(v, 'scene_graph.aether.particle_count') / 2000) * 90);
  g.clearRect(0, 0, canvas.width, canvas.height);
  g.fillStyle = str(v, 'scene_graph.aether.particle_color');
  for (let i = 0; i < n; i++) {
    const depth = rand();
    g.globalAlpha = 0.25 + depth * 0.75;
    g.beginPath();
    g.arc(rand() * canvas.width, rand() * canvas.height, 0.4 + depth * 1.3, 0, Math.PI * 2);
    g.fill();
  }
  g.globalAlpha = 1;
  g.fillStyle = 'rgba(242,244,248,0.9)';
  g.fillRect(78, 38, 64, 46);
}

/** The colour behind a value: the outline's "accent" is whatever the accent is now. */
function shown(v: Values, key: string): string {
  const value = str(v, key);
  return value === 'accent' ? str(v, 'shell.accent') : value;
}

function focus(v: Values): string {
  const w = num(v, 'input.focus_border_width') * 600;
  const ring = w > 0 ? `box-shadow:0 0 0 ${w.toFixed(1)}px ${shown(v, 'input.focus_border_color')}` : '';
  return `<div class="desk"><span class="pane back"></span><span class="pane front" style="${ring}"></span></div>`;
}

function spotlight(fill: number, dimColor: string): string {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(dimColor.slice(i, i + 2), 16));
  return `<div class="desk">
    <span class="pane a"></span><span class="pane b"></span><span class="pane c"></span>
    <span class="shade" style="background:rgba(${r},${g},${b},0.55)"></span>
    <span class="pane shown" style="width:${fill * 100}%;height:${fill * 100}%"></span></div>`;
}

function night(v: Values): string {
  const [r, g, b] = kelvin(num(v, 'night_light.temperature'));
  return `<div class="page"><span class="sheet"><i></i><i></i><i></i><b></b></span>
    <span class="warm" style="background:rgb(${r},${g},${b})"></span></div>`;
}

function picture(kind: string, v: Values): string {
  switch (kind) {
    case 'orb': return orb(v);
    case 'corner': return corner(v);
    case 'strata': return strata(v);
    case 'aether': return aether(v);
    case 'focus': return focus(v);
    case 'spotlight': return spotlight(num(v, 'shell.spotlight_fill'), str(v, 'input.backdrop_dim_color'));
    case 'night': return night(v);
  }
  return '';
}

function line(fig: HTMLElement, value: string): string {
  const name = fig.dataset.name!;
  return `${name} = ${fig.dataset.quoted === 'true' ? `"${value}"` : value}`;
}

export function previews() {
  const figures = [...document.querySelectorAll<HTMLElement>('[data-preview-key]')];
  if (!figures.length) return;
  const values: Values = new Map(figures.map((f) => [f.dataset.previewKey!, f.dataset.default!]));

  const draw = () => {
    for (const fig of figures) {
      const pic = fig.querySelector<HTMLElement>('[data-pic]')!;
      pic.innerHTML = picture(fig.dataset.picture!, values);
      const sky = pic.querySelector('canvas');
      if (sky) paintSky(sky, values);
      const value = values.get(fig.dataset.previewKey!)!;
      const changed = value !== fig.dataset.default;
      const well = fig.querySelector<HTMLInputElement>('input[type="color"]');
      if (well) well.value = shown(values, fig.dataset.previewKey!);
      fig.querySelector<HTMLElement>('[data-line]')!.textContent = line(fig, value);
      fig.querySelector<HTMLElement>('[data-reset]')!.hidden = !changed;
      fig.classList.toggle('changed', changed);
      for (const b of fig.querySelectorAll<HTMLButtonElement>('[data-choice]'))
        b.setAttribute('aria-pressed', String(b.dataset.choice === value));
    }
  };

  for (const fig of figures) {
    const key = fig.dataset.previewKey!;
    const set = (value: string) => {
      values.set(key, value);
      draw();
    };
    const input = fig.querySelector<HTMLInputElement>('input');
    if (input) {
      if (input.type !== 'color') input.value = fig.dataset.default!;
      input.addEventListener('input', () => {
        const step = input.step && input.step !== 'any' ? (input.step.split('.')[1]?.length ?? 0) : 0;
        set(input.type === 'range' ? String(parseFloat(parseFloat(input.value).toFixed(step))) : input.value);
      });
    }
    for (const b of fig.querySelectorAll<HTMLButtonElement>('[data-choice]')) b.addEventListener('click', () => set(b.dataset.choice!));
    fig.querySelector<HTMLButtonElement>('[data-reset]')!.addEventListener('click', () => {
      if (input && input.type !== 'color') input.value = fig.dataset.default!;
      set(fig.dataset.default!);
    });
    fig.querySelector<HTMLButtonElement>('[data-copy]')?.addEventListener('click', (e) => {
      navigator.clipboard?.writeText(fig.querySelector('[data-line]')!.textContent ?? '');
      const b = e.currentTarget as HTMLButtonElement;
      b.textContent = 'Copied';
      setTimeout(() => (b.textContent = 'Copy'), 1200);
    });
    fig.hidden = false;
  }
  draw();
}
