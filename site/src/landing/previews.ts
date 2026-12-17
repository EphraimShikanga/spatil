// Previews of features that aren't built yet, each on its own pane: depth of field, X-ray peek,
// the tidy desk, the minimap, curved walls and constellations.
import { DISTANCE, STRIDE, type Landing } from './live';

const html = document.documentElement;
const VISIBLE = 18;
const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el as HTMLElement | null)?.isContentEditable;

export function wirePreviews(l: Landing): void {
  const s = l.spatil!;
  const m = l.mod!;
  const signal = l.ac.signal;
  const els = l.els;
  const kick = () => l.schedule();
  const world = l.root.querySelector<HTMLElement>('[data-world]')!;
  const bySlug = (slug: string) => els.findIndex((el) => el.dataset.slug === slug);
  const paneOf = (el: EventTarget | null) => els.indexOf((el as HTMLElement | null)?.closest<HTMLElement>('[data-world] > .pane')!);
  const windowsOf = (n: number) =>
    els.map((el, i) => ({ el, i })).filter(({ el }) => Number(el.dataset.chapter) === n && ['feature', 'app'].includes(el.dataset.kind!));
  const button = (i: number, sel: string) => els[i]?.querySelector<HTMLButtonElement>(sel) ?? null;
  const chip = (slug: string) => l.root.querySelector<HTMLButtonElement>(`[data-preview-for="${slug}"]`);
  const label = (b: HTMLButtonElement, text: string, pressed: boolean) => {
    b.textContent = text;
    b.setAttribute('aria-pressed', String(pressed));
    chip(b.closest<HTMLElement>('.pane')!.dataset.slug!)?.setAttribute('aria-pressed', String(pressed));
  };
  // A card's button for a preview does what the pane's own control does.
  for (const c of l.root.querySelectorAll<HTMLButtonElement>('[data-preview-for]')) {
    const pane = els[bySlug(c.dataset.previewFor!)];
    const own = pane?.querySelector<HTMLButtonElement>('[data-try]');
    if (own) c.addEventListener('click', () => own.click(), { signal });
  }
  // Every preview ends when its chapter goes out of view.
  const ends: (() => void)[] = [];
  l.onChapter.push(() => ends.forEach((end) => end()));

  // ── depth of field: a focus pull to the pane under the cursor ──
  const dof = bySlug('depth-of-field');
  if (dof >= 0) {
    const panes = windowsOf(Number(els[dof].dataset.chapter));
    const b = button(dof, '[data-try]')!;
    let on = false;
    let hovered = -1;
    let focus = NaN;
    let last = 0;
    for (const { el, i } of panes) el.addEventListener('pointerenter', () => ((hovered = i), kick()), { signal });
    const set = (v: boolean) => {
      on = v;
      label(b, v ? 'Stop' : 'Try it', v);
      if (!v) for (const { el } of panes) el.style.filter = '';
      focus = NaN;
      kick();
    };
    b.addEventListener('click', () => set(!on), { signal });
    ends.push(() => on && set(false));
    l.onFrame.push((a, now) => {
      if (!on) return;
      const near = Math.min(...panes.map(({ i }) => a[i * STRIDE + DISTANCE]));
      const target = hovered >= 0 && panes.some(({ i }) => i === hovered) ? a[hovered * STRIDE + DISTANCE] : near;
      focus = Number.isNaN(focus) ? target : m.pull_focus(focus, target, (now - last) / 1000);
      last = now;
      if (Math.abs(target - focus) > 0.002) kick();
      for (const { el, i } of panes) {
        const px = m.blur(a[i * STRIDE + DISTANCE] - focus);
        el.style.filter = px > 0.15 ? `blur(${px.toFixed(2)}px)` : 'none';
      }
    });
  }

  // ── X-ray peek: hold X, and the panes in front go clear ──
  const xray = bySlug('x-ray-peek');
  if (xray >= 0) {
    const n = Number(els[xray].dataset.chapter);
    const panes = windowsOf(n);
    let on = false;
    const set = (v: boolean) => {
      if (on === v) return;
      on = v;
      chip('x-ray-peek')?.setAttribute('aria-pressed', String(v));
      if (!v) for (const { el } of panes) el.classList.remove('xray');
      kick();
    };
    document.addEventListener(
      'keydown',
      (e) => {
        if (e.key.toLowerCase() !== 'x' || e.repeat || e.ctrlKey || e.metaKey || e.altKey || typing(document.activeElement)) return;
        if (l.track.current() === n) set(true);
      },
      { signal },
    );
    document.addEventListener('keyup', (e) => e.key.toLowerCase() === 'x' && set(false), { signal });
    addEventListener('blur', () => set(false), { signal });
    for (const hold of [button(xray, '[data-hold]')!, chip('x-ray-peek')].filter((b) => b !== null)) {
      hold.addEventListener('pointerdown', () => set(true), { signal });
      for (const t of ['pointerup', 'pointerleave', 'pointercancel']) hold.addEventListener(t, () => set(false), { signal });
      hold.addEventListener('keydown', (e) => (e.key === ' ' || e.key === 'Enter') && (e.preventDefault(), set(true)), { signal });
      hold.addEventListener('keyup', (e) => (e.key === ' ' || e.key === 'Enter') && set(false), { signal });
    }
    ends.push(() => set(false));
    l.onFrame.push((a) => {
      if (!on) return;
      const shown = panes.filter(({ i }) => a[i * STRIDE + VISIBLE] > 0);
      const far = Math.max(...shown.map(({ i }) => a[i * STRIDE + DISTANCE]));
      for (const { el, i } of shown) el.classList.toggle('xray', i !== xray && m.see_through(a[i * STRIDE + DISTANCE], far));
    });
  }

  // ── the tidy desk: what you leave alone drifts back ──
  const tidy = bySlug('tidy-desk');
  if (tidy >= 0) {
    const n = Number(els[tidy].dataset.chapter);
    const b = button(tidy, '[data-try]')!;
    const touched = new Set<number>();
    let state: 'off' | 'waiting' | 'drifted' = 'off';
    let drifted: number[] = [];
    let timer = 0;
    // Spatil waits 20 s; nobody waits that long on a web page.
    const WAIT_MS = 6000;
    world.addEventListener(
      'pointerdown',
      (e) => {
        const i = paneOf(e.target);
        if (state !== 'off' && i >= 0 && i !== tidy) touched.add(i);
      },
      { signal, capture: true },
    );
    const drift = () => {
      for (const { i } of windowsOf(n)) {
        if (touched.has(i) || s.presented() === i || s.minimized(i)) continue;
        s.tidy(i, true);
        drifted.push(i);
      }
      state = 'drifted';
      label(b, 'Bring them back', true);
      kick();
    };
    const end = () => {
      clearTimeout(timer);
      for (const i of drifted) s.tidy(i, false);
      drifted = [];
      state = 'off';
      label(b, 'Try it', false);
      kick();
    };
    b.addEventListener(
      'click',
      () => {
        if (state !== 'off') return end();
        touched.clear();
        state = 'waiting';
        label(b, 'Now leave them alone…', true);
        timer = window.setTimeout(drift, WAIT_MS);
      },
      { signal },
    );
    ends.push(() => state !== 'off' && end());
  }

  // ── the overview pane: the site map is Spatil's overview ──
  for (const b of [button(bySlug('overview'), '[data-overview-open]'), chip('overview')]) b?.addEventListener('click', () => l.setOverview(true), { signal });

  // ── the minimap: the track from above, and this page's real frame times ──
  const map = bySlug('minimap');
  const canvas = els[map]?.querySelector<HTMLCanvasElement>('[data-minimap]');
  if (canvas) {
    const n = Number(els[map].dataset.chapter);
    const frames: number[] = [];
    l.onFrame.push((_, now) => {
      frames.push(now);
      while (frames.length && frames[0] < now - 6000) frames.shift();
    });
    const draw = () => drawMinimap(canvas, l, frames);
    let timer = 0;
    const watch = (k: number) => {
      clearInterval(timer);
      if (k !== n) return;
      draw();
      timer = window.setInterval(draw, 250);
    };
    l.onChapter.push(watch);
    watch(l.track.current());
    signal.addEventListener('abort', () => clearInterval(timer));
  }

  // ── curved walls: bend the chapter's panes into an arc around you ──
  const curved = bySlug('curved-walls');
  const bend = els[curved]?.querySelector<HTMLInputElement>('[data-bend]');
  if (bend) {
    const panes = windowsOf(Number(els[curved].dataset.chapter)).filter(({ i }) => i !== curved);
    const ids = Uint32Array.from(panes.map(({ i }) => i));
    let bent = false;
    const apply = (v: number) => {
      s.bend(ids, v);
      bent = v > 0;
      kick();
    };
    const toggle = chip('curved-walls');
    bend.addEventListener('input', () => {
      apply(Number(bend.value) / 100);
      toggle?.setAttribute('aria-pressed', String(Number(bend.value) > 0));
    }, { signal });
    toggle?.addEventListener('click', () => {
      bend.value = Number(bend.value) > 0 ? '0' : '100';
      bend.dispatchEvent(new Event('input'));
    }, { signal });
    ends.push(() => {
      if (!bent) return;
      bend.value = '0';
      bend.dispatchEvent(new Event('input'));
    });
  }

  // ── constellations: lasso panes, and they move as one ──
  const stars = bySlug('constellations');
  if (stars >= 0) {
    const b = button(stars, '[data-try]')!;
    const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    svg.classList.add('lasso');
    svg.setAttribute('aria-hidden', 'true');
    svg.style.display = 'none';
    const line = document.createElementNS('http://www.w3.org/2000/svg', 'polygon');
    svg.append(line);
    l.root.append(svg);
    signal.addEventListener('abort', () => svg.remove());
    let state: 'off' | 'drawing' | 'grouped' = 'off';
    let group: number[] = [];
    let points: [number, number][] = [];
    let drawing = false;
    const end = () => {
      for (const i of group) {
        s.untether(i);
        els[i].classList.remove('grouped');
      }
      group = [];
      state = 'off';
      svg.style.display = 'none';
      label(b, 'Try it', false);
      kick();
    };
    b.addEventListener(
      'click',
      () => {
        if (state !== 'off') return end();
        state = 'drawing';
        svg.style.display = '';
        line.setAttribute('points', '');
        label(b, 'Draw around some panes', true);
      },
      { signal },
    );
    svg.addEventListener(
      'pointerdown',
      (e) => {
        drawing = true;
        points = [[e.clientX, e.clientY]];
        svg.setPointerCapture(e.pointerId);
      },
      { signal },
    );
    svg.addEventListener(
      'pointermove',
      (e) => {
        if (!drawing) return;
        points.push([e.clientX, e.clientY]);
        line.setAttribute('points', points.map((p) => p.join(',')).join(' '));
      },
      { signal },
    );
    svg.addEventListener(
      'pointerup',
      () => {
        drawing = false;
        const n = l.track.current();
        const outline = Float32Array.from(points.flat());
        const picked = windowsOf(n)
          .filter(({ el }) => el.style.visibility !== 'hidden' && !el.hidden)
          .filter(({ el }) => {
            const r = el.getBoundingClientRect();
            return m.in_lasso(outline, r.left + r.width / 2, r.top + r.height / 2);
          })
          .map(({ i }) => i);
        line.setAttribute('points', '');
        if (picked.length < 2) return;
        group = picked;
        for (const i of group) els[i].classList.add('grouped');
        for (const i of group.slice(1)) s.tether(i, group[0]);
        state = 'grouped';
        svg.style.display = 'none';
        label(b, 'Let them go', true);
        kick();
      },
      { signal },
    );
    // The pane you grab leads; the rest keep their places around it.
    world.addEventListener(
      'pointerdown',
      (e) => {
        const i = paneOf(e.target);
        if (state !== 'grouped' || !group.includes(i) || (e.target as HTMLElement).closest('button, input')) return;
        for (const g of group) s.untether(g);
        for (const g of group) if (g !== i) s.tether(g, i);
      },
      { signal, capture: true },
    );
    document.addEventListener(
      'keydown',
      (e) => {
        if (e.key !== 'Escape' || state === 'off') return;
        e.preventDefault();
        end();
      },
      { signal, capture: true },
    );
    ends.push(() => state !== 'off' && end());
  }
}

function drawMinimap(canvas: HTMLCanvasElement, l: Landing, frames: number[]): void {
  const w = canvas.clientWidth * 2;
  const h = canvas.clientHeight * 2;
  if (!w || !h) return;
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  const g = canvas.getContext('2d')!;
  const css = getComputedStyle(html);
  const accent = css.getPropertyValue('--accent').trim() || '#5b9cff';
  const faint = css.getPropertyValue('--t3').trim() || '#2a2f38';
  const soft = css.getPropertyValue('--t2').trim() || '#7d8694';
  g.clearRect(0, 0, w, h);
  g.fillStyle = 'rgba(10, 10, 12, 0.6)';
  g.fillRect(0, 0, w, h);

  // The track from above: further back is up.
  const strip = 30;
  const places = l.data.chapters.slice(1);
  const xs = places.map((c) => c.x);
  const zs = places.map((c) => c.z);
  const [x0, x1, z0, z1] = [Math.min(...xs), Math.max(...xs), Math.min(...zs), Math.max(...zs)];
  const pad = 22;
  const sx = (w - pad * 2) / Math.max(1e-3, x1 - x0);
  const sz = (h - strip - pad * 2) / Math.max(1e-3, z1 - z0);
  const k = Math.min(sx, sz);
  const ox = (w - (x1 - x0) * k) / 2;
  const oz = (h - strip - (z1 - z0) * k) / 2;
  const at = (x: number, z: number): [number, number] => [ox + (x - x0) * k, oz + (z - z0) * k];
  g.strokeStyle = faint;
  g.lineWidth = 2;
  g.beginPath();
  places.forEach((c, i) => (i ? g.lineTo(...at(c.x, c.z)) : g.moveTo(...at(c.x, c.z))));
  g.stroke();
  const now = l.track.current();
  for (const c of places) {
    const [x, y] = at(c.x, c.z);
    g.fillStyle = c.n === now ? accent : soft;
    g.beginPath();
    g.arc(x, y, c.n === now ? 6 : 3.5, 0, Math.PI * 2);
    g.fill();
  }
  const eye = l.spatil?.camera();
  if (eye) {
    const [x, y] = at(eye[0], eye[2]);
    g.strokeStyle = accent;
    g.lineWidth = 2;
    g.beginPath();
    g.arc(x, Math.min(y, h - strip - 8), 9, 0, Math.PI * 2);
    g.stroke();
  }

  // The last 6 s in 100 ms cells, each as dense as the frames this page drew in it.
  const t = performance.now();
  const cells = 60;
  const cw = (w - 16) / cells;
  for (let c = 0; c < cells; c++) {
    const from = t - 6000 + c * 100;
    const count = frames.filter((f) => f >= from && f < from + 100).length;
    g.fillStyle = count ? accent : faint;
    g.globalAlpha = count ? Math.min(1, 0.25 + count / 6) : 0.5;
    g.fillRect(8 + c * cw, h - strip + 6, Math.max(1, cw - 2), strip - 14);
  }
  g.globalAlpha = 1;
}
