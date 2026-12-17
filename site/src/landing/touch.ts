// What the landing lets you touch: throw, minimize, present, the tethered dialog, Alt+Tab framing,
// the scene switch, night light, the bar, the render passes, the console and the terminal.
import type { Landing } from './live';

const html = document.documentElement;
const CLICK_SLOP = 5;
/** Night light when it is simply on, as Spatil's starts. */
export const NIGHT_K = 3400;

/** Where a presented pane centres on a wide screen: a 600 × 296 pane at (700, 220). */
const PRESENT_AT: [number, number] = [1000 / 1440, 368 / 900];

/** JSON as the console's frames write it: a space after each colon and comma. */
export function spaced(json: string): string {
  let out = '';
  let quoted = false;
  for (let i = 0; i < json.length; i++) {
    const c = json[i];
    out += c;
    if (c === '"' && json[i - 1] !== '\\') quoted = !quoted;
    else if (!quoted && (c === ':' || c === ',')) out += ' ';
  }
  return out;
}

const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el as HTMLElement | null)?.isContentEditable;

export function setScene(mode: 'strata' | 'aether'): void {
  localStorage.setItem('spatil.scene', mode);
  html.dataset.scene = mode;
}

export function wireTouches(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const els = l.els;
  const index = (el: Element | null) => (el ? els.indexOf(el.closest<HTMLElement>('[data-world] > .pane')!) : -1);
  const kindOf = (i: number) => els[i]?.dataset.kind;
  const chapterOf = (i: number) => Number(els[i]?.dataset.chapter);
  const kick = () => l.schedule();

  // ── throw, minimize, present ──
  let held = -1;
  let start = [0, 0];
  let moved = false;
  l.root.querySelector('[data-world]')!.addEventListener(
    'pointerdown',
    (e) => {
      const ev = e as PointerEvent;
      if (ev.button !== 0) return;
      const target = ev.target as HTMLElement;
      if (target.closest('button, a, input, textarea, select')) return;
      const i = index(target);
      if (i < 0 || !['feature', 'app', 'far'].includes(kindOf(i)!) || s.presented() === i) return;
      held = i;
      start = [ev.clientX, ev.clientY];
      moved = false;
      els[i].setPointerCapture(ev.pointerId);
      if (kindOf(i) !== 'far') s.grab(i, ev.clientX, ev.clientY, ev.timeStamp);
      kick();
    },
    { signal },
  );
  addEventListener(
    'pointermove',
    (e) => {
      if (held < 0) return;
      if (Math.hypot(e.clientX - start[0], e.clientY - start[1]) > CLICK_SLOP) moved = true;
      if (!moved) return;
      s.drag(e.clientX, e.clientY, e.timeStamp);
      kick();
    },
    { signal, passive: true },
  );
  const letGo = (e: PointerEvent) => {
    if (held < 0) return;
    const i = held;
    held = -1;
    const wasMinimized = s.minimized(i);
    s.release(e.timeStamp);
    if (!moved) {
      if (wasMinimized) s.restore(i);
      else if (els[i].querySelector('.present-view, [data-minimap], [data-bend]')) l.present(i);
    }
    kick();
  };
  addEventListener('pointerup', letGo, { signal });
  addEventListener('pointercancel', letGo, { signal });
  // ── a feature's name on the card, and what a pane brought forward offers ──
  const inChapter = (slug: string, n: number) => els.findIndex((el) => el.dataset.slug === slug && chapterOf(els.indexOf(el)) === n);
  l.root.addEventListener('click', (e) => {
    const t = e.target as HTMLElement;
    const name = t.closest<HTMLElement>('[data-show]');
    if (name) l.present(inChapter(name.dataset.show!, l.track.current()));
    const tries = t.closest<HTMLElement>('[data-pv-try]');
    if (tries || t.closest('[data-pv-close], [data-pv-go]')) {
      s.dismiss();
      kick();
    }
    if (tries) l.root.querySelector<HTMLElement>(`[data-preview-for="${tries.dataset.pvTry}"]`)?.click();
  }, { signal });

  // ── a thrown pane always comes to rest where it can be grabbed again ──
  const reach = () => {
    const n = l.track.current();
    const card = l.root.querySelector<HTMLElement>(`[data-chapter-card="${n}"] .card`);
    const phone = innerWidth <= 860;
    const centre = ['familiar', 'ask'].includes(l.data.chapters[n].slug) && innerWidth > 1180;
    const left = phone || !card ? 12 : card.getBoundingClientRect().right + 16;
    s.set_reach(left, innerWidth - (centre ? 428 : 24), 16);
  };
  l.onChapter.push(reach);
  addEventListener('resize', reach, { signal, passive: true });
  l.onRest.push(() => {
    const still = Math.abs(l.track.t - Math.round(l.track.t)) < 0.02 && !l.track.overview && s.presented() < 0 && framed < 0;
    if (still && l.track.current() > 0 && s.gather()) kick();
  });
  reach();

  l.dimmer.addEventListener('click', () => (s.dismiss(), kick()), { signal });
  const presentAt = () => (innerWidth > 860 ? s.set_present_at(...PRESENT_AT) : s.set_present_at(0.5, 0.5));
  presentAt();
  addEventListener('resize', presentAt, { signal, passive: true });
  // A window sunk behind its neighbours can't be clicked; leaving the chapter brings it home.
  l.onChapter.push(() => {
    els.forEach((_, i) => s.minimized(i) && s.restore(i));
    if (s.presented() >= 0) s.dismiss();
    kick();
  });

  // ── a window's popup menu, and the dialog it opens, which follows the window ──
  const dialog = els.findIndex((el) => el.dataset.kind === 'dialog');
  const host = els.findIndex((el) => el.dataset.slug === 'dialogs-and-popups');
  if (dialog >= 0 && host >= 0) {
    s.tether(dialog, host);
    const menu = els[host].querySelector<HTMLElement>('[data-popup]')!;
    const opener = els[host].querySelector<HTMLElement>('[data-menu]')!;
    const acts = l.root.querySelectorAll('[data-act="dialog"]');
    const popup = (on: boolean) => {
      menu.hidden = !on;
      els[host].toggleAttribute('data-menu-open', on);
      opener.setAttribute('aria-expanded', String(on));
    };
    const show = (on: boolean) => {
      popup(false);
      els[dialog].hidden = !on;
      s.set_hidden(dialog, !on);
      els[host].toggleAttribute('data-has-dialog', on);
      for (const b of acts) b.setAttribute('aria-pressed', String(on));
      kick();
    };
    const on = (el: Element | null, f: () => void) => el?.addEventListener('click', f, { signal });
    on(opener, () => (els[dialog].hidden ? popup(menu.hidden !== false) : show(false)));
    on(menu.querySelector('[data-popup-dialog]'), () => show(true));
    on(menu.querySelector('[data-popup-present]'), () => (popup(false), l.present(host)));
    on(els[dialog].querySelector('[data-dialog-close]'), () => show(false));
    for (const b of acts) on(b, () => show(els[dialog].hidden !== false));
    l.onChapter.push(() => show(false));
  }

  for (const b of l.root.querySelectorAll<HTMLButtonElement>('[data-ray]')) {
    b.addEventListener('click', () => {
      b.toggleAttribute('data-hit');
      b.textContent = b.hasAttribute('data-hit') ? 'Hit, at this angle too' : 'Click me at any angle';
    }, { signal });
  }

  // ── Alt+Tab framing, the overview, Esc ──
  let framed = -1;
  const findPanes = els
    .map((el, i) => ({ el, i }))
    .filter(({ el }) => el.dataset.kind === 'feature' && Number(el.dataset.chapter) === 3)
    .map(({ i }) => i);
  document.addEventListener(
    'keydown',
    (e) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || typing(document.activeElement)) return;
      const menuOpen = !document.querySelector<HTMLElement>('nav#site-menu')?.hidden || document.querySelector<HTMLDialogElement>('dialog[open]');
      if (e.key === 'Escape') {
        if (menuOpen) return;
        if (s.presented() >= 0) s.dismiss();
        else if (framed >= 0) {
          framed = -1;
          s.unframe();
        } else l.setOverview(!l.track.overview);
        kick();
      } else if ((e.key === 'ArrowRight' || e.key === 'ArrowLeft') && l.track.current() === 3 && findPanes.length) {
        e.preventDefault();
        const k = findPanes.indexOf(framed);
        const step = e.key === 'ArrowRight' ? 1 : -1;
        framed = findPanes[(k + step + findPanes.length + (k < 0 && step < 0 ? 1 : 0)) % findPanes.length];
        s.frame_pane(framed);
        kick();
      }
    },
    { signal },
  );
  addEventListener('scroll', () => (framed = -1), { signal, passive: true });

  // ── the scene ──
  const syncScene = () => {
    const mode = html.dataset.scene === 'aether' ? 'aether' : 'strata';
    s.set_aether(mode === 'aether');
    for (const b of document.querySelectorAll<HTMLButtonElement>('[data-scene-set], [data-scene]')) {
      b.setAttribute('aria-pressed', String((b.dataset.sceneSet ?? b.dataset.scene) === mode));
    }
    kick();
  };
  const watch = new MutationObserver(syncScene);
  watch.observe(html, { attributes: true, attributeFilter: ['data-scene'] });
  signal.addEventListener('abort', () => watch.disconnect());
  l.root.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-scene-set]');
    if (b) setScene(b.dataset.sceneSet as 'strata' | 'aether');
  }, { signal });
  syncScene();

  // ── night light ──
  l.onNight.push((on) => {
    l.root.querySelector('[data-pass="night"]')?.setAttribute('aria-pressed', String(on));
    markPass('night', on);
  });

  // ── Familiar off: a bar of your own ──
  const familiar = l.root.querySelector<HTMLButtonElement>('[data-familiar]');
  const setFamiliar = (on: boolean) => {
    familiar?.setAttribute('aria-checked', String(on));
    if (on) delete html.dataset.familiar;
    else html.dataset.familiar = 'off';
    l.root.querySelector<HTMLElement>('[data-topbar]')!.hidden = on;
  };
  familiar?.addEventListener('click', () => setFamiliar(familiar.getAttribute('aria-checked') !== 'true'), { signal });
  l.root.querySelector('[data-topbar-familiar]')?.addEventListener('click', () => setFamiliar(true), { signal });
  signal.addEventListener('abort', () => {
    delete html.dataset.familiar;
    delete html.dataset.hud;
    delete html.dataset.cursor;
  });

  // ── the render passes ──
  function markPass(key: string, on: boolean) {
    const pane = els.find((el) => el.dataset.kind === 'pass' && el.dataset.key === key);
    pane?.toggleAttribute('data-off', !on);
  }
  let unseen: number[] = [];
  const passes: Record<string, (on: boolean) => void> = {
    shadows: (on) => s.set_pass('shadows', on),
    grid: (on) => (s.set_pass('grid', on), s.set_pass('particles', on)),
    windows: (on) => {
      if (!on) unseen = els.map((_, i) => i).filter((i) => ['feature', 'app', 'shot', 'lead'].includes(kindOf(i)!) && !els[i].hidden);
      for (const i of unseen) {
        els[i].hidden = !on;
        s.set_hidden(i, !on);
      }
    },
    hud: (on) => (on ? delete html.dataset.hud : (html.dataset.hud = 'off')),
    night: (on) => l.nightLight(on ? NIGHT_K : 6500),
    cursor: (on) => (on ? delete html.dataset.cursor : (html.dataset.cursor = 'off')),
  };
  l.root.addEventListener('click', (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-pass]');
    if (!b) return;
    const key = b.dataset.pass!;
    const on = b.getAttribute('aria-pressed') !== 'true';
    b.setAttribute('aria-pressed', String(on));
    passes[key]?.(on);
    markPass(key, on);
    kick();
  }, { signal });
  markPass('night', false);

  // ── the console ──
  const form = l.root.querySelector<HTMLFormElement>('[data-console]');
  const log = l.root.querySelector<HTMLElement>('[data-log]');
  const line = (cls: string, mark: string, text: string) => {
    const p = document.createElement('p');
    p.className = cls;
    const m = document.createElement('span');
    m.textContent = mark;
    const c = document.createElement('code');
    c.textContent = text;
    p.append(m, c);
    log!.append(p);
    while (log!.children.length > 40) log!.firstElementChild!.remove();
    log!.scrollTop = log!.scrollHeight;
  };
  const run = (text: string) => {
    line('in', '›', text);
    // A spatil msg line shows the JSON it sends, so the two forms teach each other.
    const sent = l.mod!.command_json(text);
    if (!text.startsWith('{') && !sent.startsWith('{"error"')) line('via', '=', spaced(sent));
    const reply = s.console(text);
    line(reply.includes('"error"') ? 'err' : 'out', ' ', spaced(reply));
    const mode = s.is_aether() ? 'aether' : 'strata';
    if (html.dataset.scene !== mode) setScene(mode);
    kick();
  };
  if (form && log) {
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const input = form.elements.namedItem('line') as HTMLInputElement;
      if (input.value.trim()) run(input.value.trim());
    }, { signal });
  }

  // ── the terminal ──
  const copy = l.root.querySelector<HTMLButtonElement>('[data-copy]');
  copy?.addEventListener('click', async () => {
    const text = [...l.root.querySelectorAll('[data-cmd]')].map((c) => c.textContent).join('\n');
    try {
      await navigator.clipboard.writeText(text);
      copy.textContent = 'Copied';
    } catch {
      copy.textContent = 'Select and copy';
    }
    setTimeout(() => (copy.textContent = 'Copy'), 1600);
  }, { signal });
  // A link can ask for one feature: its pane comes forward once the camera has arrived.
  const asked = new URLSearchParams(location.search).get('show');
  if (asked) setTimeout(() => !signal.aborted && l.present(inChapter(asked, l.track.current())), 900);

  // A control in a card that isn't in view takes the scroll there when it gets focus.
  l.root.addEventListener('focusin', (e) => {
    const frame = (e.target as HTMLElement).closest<HTMLElement>('[data-chapter-card]');
    if (!frame || frame.classList.contains('active')) return;
    scrollTo({ top: l.track.scrollFor(Number(frame.dataset.chapterCard)), behavior: 'instant' });
  }, { signal });
}
