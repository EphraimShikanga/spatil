// What the landing lets you touch: throw, minimize, present, the tethered dialog, Alt+Tab framing,
// the scene switch, night light, the bar, the render passes, the console and the terminal.
import type { Landing } from './live';

const html = document.documentElement;
const CLICK_SLOP = 5;

/** Where a presented pane centres on a wide screen: the W1 frame's 600 × 296 pane at (700, 220). */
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
      if (i < 0 || !['feature', 'app'].includes(kindOf(i)!) || s.presented() === i) return;
      held = i;
      start = [ev.clientX, ev.clientY];
      moved = false;
      els[i].setPointerCapture(ev.pointerId);
      s.grab(i, ev.clientX, ev.clientY, ev.timeStamp);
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
      else if (l.track.current() === 2 && els[i].classList.contains('s-works')) s.present(i);
    }
    kick();
  };
  addEventListener('pointerup', letGo, { signal });
  addEventListener('pointercancel', letGo, { signal });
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

  // ── the dialog that follows its window ──
  const dialog = els.findIndex((el) => el.dataset.kind === 'dialog');
  const host = els.findIndex((el) => el.dataset.slug === 'window-states');
  if (dialog >= 0 && host >= 0) {
    s.tether(dialog, host);
    const show = (on: boolean) => {
      els[dialog].hidden = !on;
      s.set_hidden(dialog, !on);
      kick();
    };
    els[host].querySelector('[data-menu]')?.addEventListener('click', () => show(els[dialog].hidden !== false), { signal });
    els[dialog].querySelector('[data-dialog-close]')?.addEventListener('click', () => show(false), { signal });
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
  for (const el of els) {
    if (el.dataset.kind !== 'label') continue;
    el.querySelector('a')!.addEventListener('click', (e) => {
      e.preventDefault();
      const n = chapterOf(index(el));
      l.setOverview(false);
      scrollTo({ top: l.track.scrollFor(n), behavior: 'instant' });
    }, { signal });
  }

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
  const night = l.root.querySelector<HTMLInputElement>('[data-night]');
  const nightOut = l.root.querySelector<HTMLOutputElement>('[data-night-out]');
  const setNight = (k: number) => {
    l.nightLight(k);
    const text = k >= 6500 ? 'Off' : `${k} K`;
    if (nightOut) nightOut.textContent = text;
    night?.setAttribute('aria-valuetext', text);
    const pass = l.root.querySelector<HTMLButtonElement>('[data-pass="night"]');
    pass?.setAttribute('aria-pressed', String(k < 6500));
    markPass('night', k < 6500);
  };
  night?.addEventListener('input', () => setNight(Number(night.value)), { signal });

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
  const passes: Record<string, (on: boolean) => void> = {
    shadows: (on) => s.set_pass('shadows', on),
    grid: (on) => (s.set_pass('grid', on), s.set_pass('particles', on)),
    windows: (on) =>
      els.forEach((el, i) => {
        if (!['feature', 'app', 'shot', 'lead'].includes(el.dataset.kind!)) return;
        el.hidden = !on;
        s.set_hidden(i, !on);
      }),
    hud: (on) => (on ? delete html.dataset.hud : (html.dataset.hud = 'off')),
    night: (on) => {
      const k = on ? Math.min(Number(night?.value ?? 6500), 6400) : 6500;
      if (night) night.value = String(on && k >= 6500 ? 3400 : k);
      setNight(on ? Number(night?.value ?? 3400) : 6500);
    },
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
  l.root.querySelector('[data-see-everything]')?.addEventListener('click', () => l.setOverview(true), { signal });

  // A control in a card that isn't in view takes the scroll there when it gets focus.
  l.root.addEventListener('focusin', (e) => {
    const frame = (e.target as HTMLElement).closest<HTMLElement>('[data-chapter-card]');
    if (!frame || frame.classList.contains('active')) return;
    scrollTo({ top: l.track.scrollFor(Number(frame.dataset.chapterCard)), behavior: 'instant' });
  }, { signal });
}
