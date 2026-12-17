// Chapters 12 and 13: the share picker, direct scanout and frosted glass.
import type { Landing } from './live';
import { toast } from './memory';

const html = document.documentElement;
/** Where the passes collapse to when a window is fullscreen: the last one's place. */
const SCANOUT: [number, number, number] = [0.396, 0.138, -0.1];

export function wirePasses(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const pane = (slug: string) => l.els.find((el) => el.dataset.slug === slug);
  const chip = (slug: string) => l.root.querySelector(`[data-preview-for="${slug}"]`);
  const ends: (() => void)[] = [];
  l.onChapter.push(() => ends.forEach((end) => end()));
  /** A preview that is on or off: its pane's button starts it, the same button or leaving ends it. */
  const toggle = (slug: string, set: (on: boolean) => void) => {
    const b = pane(slug)?.querySelector<HTMLElement>('[data-try]');
    let on = false;
    const to = (v: boolean) => {
      if (v === on) return;
      on = v;
      set(v);
      for (const el of [b, chip(slug)]) el?.setAttribute('aria-pressed', String(v));
      l.schedule();
    };
    b?.addEventListener('click', () => to(!on), { signal });
    ends.push(() => to(false));
    return to;
  };

  // ── glass: panes blur what is behind them ──
  toggle('glass', (on) => html.toggleAttribute('data-glass', on));

  // ── direct scanout: with a window fullscreen, nine passes become none ──
  const passes = l.els.map((el, i) => ({ el, i })).filter(({ el }) => el.dataset.kind === 'pass');
  toggle('direct-scanout', (on) => {
    l.root.toggleAttribute('data-scanout', on);
    passes.forEach(({ i }, k) => {
      if (on) s.stand(i, SCANOUT[0], SCANOUT[1], SCANOUT[2] + k * 0.001);
      else s.send_home(i, false);
    });
  });

  // ── the share picker ──
  const i = l.els.findIndex((el) => el.dataset.key === 'portal');
  const picker = l.els[i];
  if (picker) {
    const choices = [...picker.querySelectorAll<HTMLButtonElement>('[data-share]')];
    const own = l.els.filter((el) => el.dataset.kind === 'feature' && el.dataset.chapter === picker.dataset.chapter && el.classList.contains('s-works'));
    const choose = (what: string) => {
      for (const b of choices) b.setAttribute('aria-pressed', String(b.dataset.share === what));
      own.forEach((el, k) => el.classList.toggle('grouped', what === 'window' ? k === 0 : what === 'constellation' ? k < 3 : false));
      l.root.toggleAttribute('data-share-view', what === 'view');
    };
    const to = toggle('spatil-portal', (on) => {
      picker.hidden = !on;
      s.set_hidden(i, !on);
      choose(on ? 'constellation' : '');
    });
    for (const b of choices) b.addEventListener('click', () => choose(b.dataset.share!), { signal });
    picker.querySelector('[data-share-cancel]')!.addEventListener('click', () => to(false), { signal });
    picker.querySelector('[data-share-go]')!.addEventListener('click', () => {
      to(false);
      toast(l, 'On your desk, the call would see just that, and nothing else.');
    }, { signal });
  }
  signal.addEventListener('abort', () => html.removeAttribute('data-glass'));
}
