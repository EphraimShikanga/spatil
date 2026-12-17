// Chapter 6: the agent's sample request. Familiar plays it, and each step of its plan really
// moves the windows it names, through the same commands the console takes.
import type { Landing } from './live';
import type { FamiliarEvent } from './familiar';
import { CAST, MOVES, type Spot } from './cast';

export function wireAsk(l: Landing): void {
  const s = l.spatil!;
  const host = l.familiar!;
  const signal = l.ac.signal;
  const ask = l.data.chapters.findIndex((c) => c.slug === 'ask');
  const cast = CAST.map((w) => ({ ...w, i: l.els.findIndex((el) => el.dataset.key === w.key) })).filter((w) => w.i >= 0);
  const log = l.root.querySelector<HTMLElement>('[data-agent-log]');
  const chips = [...l.root.querySelectorAll<HTMLButtonElement>('[data-preview-for="agent"], [data-preview-for="clipboard-history"]')];
  if (!cast.length) return;
  let clipboard = false;
  let answered = false;
  let out = false;

  const send = (line: string) => {
    s.console(line);
    if (!log) return;
    const p = document.createElement('p');
    p.textContent = line.replace('spatil msg ', '');
    log.append(p);
  };
  const move = (key: string, [x, y, z]: Spot) => {
    const w = cast.find((c) => c.key === key);
    const state = JSON.parse(s.console('{"command": "scene_state"}')) as { data?: { windows: { id: number; title: string }[] } };
    const id = state.data?.windows.find((v) => v.title === w?.title)?.id;
    if (id) send(`{"command": "move", "window_id": ${id}, "args": [${x}, ${y}, ${z}]}`);
  };
  const show = (on: boolean) => {
    for (const { i } of cast) {
      l.els[i].hidden = !on;
      l.els[i].classList.remove('grouped');
      s.set_hidden(i, !on);
    }
    log?.replaceChildren();
    out = on;
    l.schedule();
  };
  const home = () => {
    for (const w of cast) {
      move(w.key, w.home);
      l.els[w.i].classList.remove('grouped');
    }
    log?.replaceChildren();
    l.schedule();
  };
  const begin = () => {
    if (out) return home();
    for (const { i } of cast) s.send_home(i, true);
    show(true);
  };
  const step = (n: number) => {
    if (!out) begin();
    for (const [key, to] of MOVES[n - 1] ?? []) {
      move(key, to);
      if (n === 1) l.els[cast.find((c) => c.key === key)!.i].classList.add('grouped');
    }
    l.schedule();
  };

  const pressed = (slug: string) => chips.forEach((c) => c.setAttribute('aria-pressed', String(c.dataset.previewFor === slug)));
  host.onEvent.push((e: FamiliarEvent) => {
    if (l.track.current() !== ask) return;
    if (e.kind === 'step') step(e.step);
    else if (e.kind === 'undo') home();
    else if (e.kind !== 'phase') return;
    else if (e.phase === 'listening' && !clipboard) begin();
    else if (e.phase === 'answering') answered = true;
    else if (e.phase === 'idle') {
      pressed('');
      // Once one request is answered, the next hold of the orb asks the other.
      if (answered) host.exchange((clipboard = !clipboard));
      answered = false;
    }
  });
  const play = (which: boolean) => {
    clipboard = which;
    pressed(which ? 'clipboard-history' : 'agent');
    host.with((v) => {
      v.close();
      v.play_exchange(which);
    });
  };
  for (const c of chips) c.addEventListener('click', () => play(c.dataset.previewFor === 'clipboard-history'), { signal });
  const tryClipboard = l.els.find((el) => el.dataset.slug === 'clipboard-history')?.querySelector('[data-try]');
  tryClipboard?.addEventListener('click', () => play(true), { signal });

  l.onChapter.push((n) => {
    if (n === ask) return;
    if (out) {
      for (const { i } of cast) s.send_home(i, true);
      show(false);
    }
    clipboard = answered = false;
    pressed('');
    host.exchange(false);
  });
}
