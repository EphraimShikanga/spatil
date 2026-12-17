// The world's memory on the page: undo, the timeline, places and session restore, then replay,
// bug bundles and the scene inspector.
import { STRIDE, type Landing } from './live';

const html = document.documentElement;
const SESSION = 'spatil.session';
const PLACE = 'spatil.place';
const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el as HTMLElement | null)?.isContentEditable;

export function toast(l: Landing, text: string): void {
  const t = l.root.querySelector<HTMLElement>('[data-toast]');
  if (!t) return;
  t.textContent = text;
  t.hidden = false;
  clearTimeout(Number(t.dataset.timer));
  t.dataset.timer = String(window.setTimeout(() => (t.hidden = true), 2800));
}

/** The panes' order as a short hash: a saved arrangement only applies to the layout it came from. */
function signature(els: HTMLElement[]): string {
  let h = 2166136261;
  for (const el of els) {
    for (const c of `${el.dataset.slug ?? el.dataset.kind}|`) {
      h ^= c.charCodeAt(0);
      h = Math.imul(h, 16777619);
    }
  }
  return (h >>> 0).toString(36);
}

export function wireMemory(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const els = l.els;
  const kick = () => l.schedule();
  const world = l.root.querySelector<HTMLElement>('[data-world]')!;
  const bySlug = (slug: string) => els.findIndex((el) => el.dataset.slug === slug);
  const button = (slug: string, sel = '[data-try]') => els[bySlug(slug)]?.querySelector<HTMLButtonElement>(sel) ?? null;
  const chapterOf = (slug: string) => Number(els[bySlug(slug)]?.dataset.chapter ?? -1);
  const title = (i: number) => els[i]?.querySelector('.head span, .head')?.textContent?.trim() || 'That pane';
  const ends: (() => void)[] = [];
  l.onChapter.push(() => ends.forEach((end) => end()));
  const sig = signature(els);
  const sealed = (text: string) => `${sig}.${text}`;
  const unseal = (saved: string | null) => {
    if (!saved) return null;
    const dot = saved.indexOf('.');
    return dot > 0 && saved.slice(0, dot) === sig ? saved.slice(dot + 1) : null;
  };
  let scrubbing = false;

  // ── session restore: a reload keeps your arrangement, and a ?place= link brings someone's ──
  const link = new URLSearchParams(location.search).get('place');
  if (link !== null) {
    const text = unseal(link);
    if (text !== null && s.apply_arrangement(text)) toast(l, 'You are in a place someone saved.');
    else toast(l, 'That place was saved from another version of this page.');
  } else {
    const text = unseal(localStorage.getItem(SESSION));
    if (text && s.apply_arrangement(text)) toast(l, 'Your panes are where you left them.');
  }
  kick();
  const remember = () => {
    if (scrubbing || s.replaying()) return;
    const text = s.arrangement();
    if (text) localStorage.setItem(SESSION, sealed(text));
    else localStorage.removeItem(SESSION);
  };
  l.onRest.push(remember);
  button('session-restore')?.addEventListener(
    'click',
    () => {
      localStorage.removeItem(SESSION);
      s.apply_arrangement('');
      kick();
      toast(l, 'Forgotten: every pane is back where the page put it.');
    },
    { signal },
  );

  // ── world undo: Ctrl+Z takes back the last throw, minimize, restore or console move ──
  const undo = () => {
    if (s.replaying()) return;
    const i = s.undo();
    kick();
    toast(l, i >= 0 ? `Undone: ${title(i)} is back.` : 'Nothing to undo. Throw a pane first.');
  };
  document.addEventListener(
    'keydown',
    (e) => {
      if (e.key.toLowerCase() !== 'z' || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || typing(document.activeElement)) return;
      e.preventDefault();
      undo();
    },
    { signal },
  );
  button('world-undo')?.addEventListener('click', undo, { signal });

  // ── the timeline: scrub back through this visit on the ruler; letting go returns to now ──
  const ruler = l.root.querySelector<HTMLElement>('[data-timeline]');
  const scrub = ruler?.querySelector<HTMLInputElement>('[data-scrub]');
  if (ruler && scrub) {
    let holding = false;
    let settle = 0;
    let raf = 0;
    const opened = performance.now();
    const marks = [...ruler.querySelectorAll<HTMLElement>('[data-mark]')];
    const at = ruler.querySelector<HTMLElement>('[data-at]')!;
    const span = () => {
      const t = s.timeline_span();
      return t.length === 2 && t[1] - t[0] >= 1 ? [t[0], t[1]] : [opened, performance.now()];
    };
    // Times on the page's clock, as the wall clock read them; a short visit shows seconds.
    const clockAt = (t: number, wide: boolean) =>
      new Date(Date.now() - (performance.now() - t)).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: wide ? undefined : '2-digit', hour12: false });
    const paint = () => {
      const [a, b] = span();
      const wide = b - a > 4 * 60_000;
      marks.forEach((m, k) => (m.textContent = k === marks.length - 1 ? 'now' : clockAt(a + ((b - a) * k) / (marks.length - 1), wide)));
      const v = Number(scrub.value) / 1000;
      ruler.style.setProperty('--at', v.toFixed(4));
      at.textContent = clockAt(a + (b - a) * v, wide);
      scrub.setAttribute('aria-valuetext', at.textContent);
    };
    l.onChapter.push(paint);
    paint();
    const show = (v: number) => {
      const t = s.timeline_span();
      if (t.length < 2 || t[1] - t[0] < 1) return false;
      scrubbing = true;
      s.show_time(t[0] + ((t[1] - t[0]) * v) / 1000);
      paint();
      kick();
      return true;
    };
    const back = () => {
      cancelAnimationFrame(raf);
      raf = 0;
      clearTimeout(settle);
      scrub.value = '1000';
      paint();
      if (!scrubbing) return;
      scrubbing = false;
      s.end_show();
      kick();
    };
    scrub.addEventListener('pointerdown', () => (holding = true), { signal });
    scrub.addEventListener('pointerup', () => ((holding = false), back()), { signal });
    scrub.addEventListener(
      'input',
      () => {
        if (!show(Number(scrub.value))) {
          scrub.value = '1000';
          paint();
          toast(l, 'Move something first: the timeline keeps each moment the world comes to rest.');
          return;
        }
        clearTimeout(settle);
        if (!holding) settle = window.setTimeout(back, 1200);
      },
      { signal },
    );
    // Rewind: the slider sweeps back to the start of the visit, waits, and returns to now.
    const rewind = button('timeline');
    rewind?.addEventListener(
      'click',
      () => {
        if (raf) return back();
        if (!show(1000)) return toast(l, 'Move something first: the timeline keeps each moment the world comes to rest.');
        const start = performance.now();
        const step = (now: number) => {
          const t = now - start;
          const v = t < 2400 ? 1000 * (1 - t / 2400) : t < 3000 ? 0 : 1000 * Math.min(1, (t - 3000) / 1400);
          scrub.value = String(Math.round(v));
          show(v);
          if (t < 4400) raf = requestAnimationFrame(step);
          else back();
        };
        raf = requestAnimationFrame(step);
      },
      { signal },
    );
    ends.push(back);
  }

  // ── places: save the arrangement, in the browser and as a link ──
  const save = button('places');
  const recall = button('places', '[data-recall]');
  if (save && recall) {
    recall.disabled = unseal(localStorage.getItem(PLACE)) === null;
    save.addEventListener(
      'click',
      async () => {
        const text = s.arrangement();
        localStorage.setItem(PLACE, sealed(text));
        recall.disabled = false;
        const url = new URL(location.href);
        url.search = `?place=${encodeURIComponent(sealed(text))}`;
        url.hash = `#${l.data.chapters[chapterOf('places')]?.slug ?? ''}`;
        try {
          await navigator.clipboard.writeText(url.toString());
          toast(l, 'Saved. A link to this place is on your clipboard.');
        } catch {
          toast(l, 'Saved in this browser.');
        }
      },
      { signal },
    );
    recall.addEventListener(
      'click',
      () => {
        const text = unseal(localStorage.getItem(PLACE));
        if (text === null || !s.apply_arrangement(text)) return toast(l, 'No saved place here yet.');
        kick();
        toast(l, 'Back to your saved place.');
      },
      { signal },
    );
  }

  // ── input replay: the last 30 seconds, played back; Esc stops it ──
  const pill = l.root.querySelector<HTMLElement>('[data-replay-pill]')!;
  const bar = pill.querySelector<HTMLElement>('[data-replay-bar]')!;
  let watching = 0;
  const finished = () => {
    cancelAnimationFrame(watching);
    watching = 0;
    delete html.dataset.replaying;
    pill.hidden = true;
    l.update(false);
  };
  const watch = () => {
    if (!s.replaying()) return finished();
    bar.style.setProperty('--p', `${Math.round(s.replay_progress() * 100)}%`);
    watching = requestAnimationFrame(watch);
  };
  const stop = () => {
    if (!s.replaying()) return;
    s.stop_replay();
    kick();
    finished();
  };
  button('input-replay')?.addEventListener(
    'click',
    () => {
      if (s.replaying()) return stop();
      if (scrubbing) return;
      if (!s.start_replay()) return toast(l, 'Nothing to replay yet. Throw a pane or scroll, then try again.');
      html.dataset.replaying = '';
      pill.hidden = false;
      kick();
      watching = requestAnimationFrame(watch);
    },
    { signal },
  );
  pill.addEventListener('click', stop, { signal });
  document.addEventListener('keydown', (e) => e.key === 'Escape' && s.replaying() && (e.preventDefault(), stop()), { signal, capture: true });
  ends.push(stop);

  // ── bug bundles: B saves the frame and the scene, as Spatil's own key does ──
  let wanted = false;
  const bundle = () => {
    wanted = true;
    kick();
  };
  l.onFrame.push((a) => {
    if (!wanted) return;
    wanted = false;
    const stamp = new Date().toISOString().slice(0, 19).replace('T', '_').replaceAll(':', '-');
    const shot = drawBundle(l, a);
    shot.toBlob((blob) => blob && download(blob, `spatil-bug-${stamp}.png`), 'image/png');
    const report = {
      ...JSON.parse(s.bundle()),
      page: {
        path: location.pathname + location.hash,
        chapter: l.track.current(),
        viewport: [innerWidth, innerHeight],
        device_pixel_ratio: devicePixelRatio,
        scene: html.dataset.scene ?? 'strata',
        motion: html.dataset.motion ?? 'full',
        browser: navigator.userAgent,
      },
      saved_at: new Date().toISOString(),
    };
    download(new Blob([JSON.stringify(report, null, 2) + '\n'], { type: 'application/json' }), `spatil-bug-${stamp}.json`);
    toast(l, 'Bug bundle saved: a picture and the scene, in your downloads.');
  });
  button('bug-bundles')?.addEventListener('click', bundle, { signal });
  document.addEventListener(
    'keydown',
    (e) => {
      if (e.key.toLowerCase() !== 'b' || e.repeat || e.ctrlKey || e.metaKey || e.altKey || typing(document.activeElement)) return;
      if (l.track.current() === chapterOf('bug-bundles')) bundle();
    },
    { signal },
  );

  // ── the scene inspector: click a pane to see its node ──
  const panel = l.root.querySelector<HTMLElement>('[data-inspector]')!;
  const out = panel.querySelector<HTMLElement>('[data-inspector-out]')!;
  const inspectButton = button('scene-inspector');
  let inspecting = false;
  let picked = -1;
  const show = () => {
    if (picked < 0) return;
    const { title, index, chapter, status, ...rest } = JSON.parse(s.inspect(picked));
    const text = JSON.stringify({ title, index, chapter, status, ...rest }, null, 2);
    out.textContent = text.replace(/\[\s+([^[\]{}]*?)\s+\]/g, (_, inner: string) => `[${inner.split(/,\s*/).join(', ')}]`);
  };
  const inspect = (on: boolean) => {
    inspecting = on;
    panel.hidden = !on;
    html.toggleAttribute('data-inspecting', on);
    inspectButton?.setAttribute('aria-pressed', String(on));
    l.root.querySelector('[data-preview-for="scene-inspector"]')?.setAttribute('aria-pressed', String(on));
    els[picked]?.classList.remove('inspected');
    picked = -1;
    out.textContent = 'Click a pane.';
  };
  inspectButton?.addEventListener('click', () => inspect(!inspecting), { signal });
  panel.querySelector('[data-inspector-close]')?.addEventListener('click', () => inspect(false), { signal });
  world.addEventListener(
    'pointerdown',
    (e) => {
      if (!inspecting || (e.target as HTMLElement).closest('button, input, textarea')) return;
      const i = els.indexOf((e.target as HTMLElement).closest<HTMLElement>('[data-world] > .pane')!);
      if (i < 0) return;
      e.stopPropagation();
      e.preventDefault();
      els[picked]?.classList.remove('inspected');
      picked = i;
      els[i].classList.add('inspected');
      show();
    },
    { signal, capture: true },
  );
  l.onFrame.push(() => inspecting && show());
  document.addEventListener('keydown', (e) => e.key === 'Escape' && inspecting && inspect(false), { signal });
  ends.push(() => inspecting && inspect(false));
}

function download(blob: Blob, name: string): void {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 2000);
}

/** The canvas as drawn this frame, with every DOM pane outlined and named where it stands. */
function drawBundle(l: Landing, a: Float32Array): HTMLCanvasElement {
  const src = l.canvas;
  const shot = document.createElement('canvas');
  shot.width = src.width;
  shot.height = src.height;
  const g = shot.getContext('2d')!;
  g.fillStyle = '#0a0a0c';
  g.fillRect(0, 0, shot.width, shot.height);
  g.drawImage(src, 0, 0);
  const k = src.width / innerWidth;
  g.lineWidth = 1.5 * k;
  g.font = `${12 * k}px ui-monospace, monospace`;
  l.els.forEach((el, i) => {
    if (el.style.visibility === 'hidden' || el.hidden || el.dataset.kind === 'chapter') return;
    const m = a.subarray(i * STRIDE, i * STRIDE + 16);
    const [w, h] = [el.offsetWidth, el.offsetHeight];
    const corner = (u: number, v: number) => {
      const x = m[0] * u + m[4] * v + m[12];
      const y = m[1] * u + m[5] * v + m[13];
      const q = m[3] * u + m[7] * v + m[15];
      return [(x / q) * k, (y / q) * k] as const;
    };
    const quad = [corner(0, 0), corner(w, 0), corner(w, h), corner(0, h)];
    g.globalAlpha = Math.max(0.35, Number(el.style.opacity || 1));
    g.strokeStyle = '#5b9cff';
    g.beginPath();
    quad.forEach(([x, y], n) => (n ? g.lineTo(x, y) : g.moveTo(x, y)));
    g.closePath();
    g.stroke();
    const name = el.querySelector('.head span, .head')?.textContent?.trim() || el.dataset.kind || '';
    g.fillStyle = '#e8ecf2';
    g.fillText(name, quad[0][0] + 6 * k, quad[0][1] + 16 * k);
  });
  g.globalAlpha = 1;
  return shot;
}
