// The walk between walls: scroll to a camera on Spatil's spring, the stops, the chapter filter and what a pane says.
const html = document.documentElement;
const [STIFFNESS, DAMPING] = [220, 22];
/** How far apart the walls stand, px. */
const DEPTH = 1500;
const CELL = 150;

export function walk(): void {
  const root = document.querySelector<HTMLElement>('[data-walk].walk');
  if (!root) return;
  const ac = new AbortController();
  const { signal } = ac;
  const walls = [...root.querySelectorAll<HTMLElement>('[data-wall]')];
  const stops = [...document.querySelectorAll<HTMLAnchorElement>('[data-stop]')];
  const ground = root.querySelector<HTMLElement>('[data-ground]')!;
  const aside = Number(root.dataset.aside);
  const still = () => html.dataset.motion === 'reduce' || innerWidth < 1000 || innerHeight < 720;
  let [at, speed, raf, then] = [0, 0, 0, 0];

  const place = () => {
    const here = Math.round(at);
    walls.forEach((w, i) => {
      const ahead = i - at;
      const show = ahead > -0.5 && ahead < 3.2;
      w.classList.toggle('here', i === here && Math.abs(ahead) < 0.3);
      w.style.visibility = show ? 'visible' : 'hidden';
      if (!show) return;
      w.style.transform = `translate3d(${ahead * aside}px, 0, ${-ahead * DEPTH}px)`;
      w.style.opacity = String(ahead < 0 ? Math.max(0, 1 + ahead * 3.2) : Math.max(0, 1 - ahead * 0.3) * (ahead > 0.05 ? 0.75 : 1));
      w.style.zIndex = String(50 - i);
    });
    ground.style.setProperty('--at', `${(at * DEPTH) % CELL}px`);
    ground.style.setProperty('--side', `${-(at * aside) % CELL}px`);
    stops.forEach((s, i) => (i === here ? s.setAttribute('aria-current', 'true') : s.removeAttribute('aria-current')));
  };
  const goal = () => Math.max(0, Math.min(walls.length - 1, scrollY / Math.max(1, innerHeight)));
  const frame = (now: number) => {
    raf = 0;
    let left = Math.min(0.05, (now - then) / 1000);
    then = now;
    while (left > 0) {
      const dt = Math.min(left, 1 / 240);
      speed += ((goal() - at) * STIFFNESS - speed * DAMPING) * dt;
      at += speed * dt;
      left -= dt;
    }
    if (Math.abs(goal() - at) < 0.0005 && Math.abs(speed) < 0.005) [at, speed] = [goal(), 0];
    place();
    if (speed || at !== goal()) raf = requestAnimationFrame(frame);
  };
  const kick = () => {
    if (raf || html.dataset.walk !== 'on') return;
    then = performance.now();
    raf = requestAnimationFrame(frame);
  };
  const go = (i: number, cut = false) => {
    if (html.dataset.walk !== 'on') return walls[i].scrollIntoView();
    scrollTo({ top: i * innerHeight, behavior: 'instant' });
    if (cut) [at, speed] = [i, 0];
    place();
    kick();
  };
  const set = () => {
    const was = html.dataset.walk === 'on';
    const on = !still();
    if (on) html.dataset.walk = 'on';
    else delete html.dataset.walk;
    if (on) {
      at = goal();
      place();
    } else if (was) {
      for (const w of walls) w.removeAttribute('style');
      for (const s of stops) s.removeAttribute('aria-current');
    }
  };
  const named = () => walls.findIndex((w) => w.id === location.hash.slice(1));

  set();
  if (named() > 0) go(named(), true);
  addEventListener('scroll', kick, { signal, passive: true });
  addEventListener('resize', set, { signal, passive: true });
  addEventListener('hashchange', () => named() >= 0 && go(named()), { signal });
  const motion = new MutationObserver(set);
  motion.observe(html, { attributes: true, attributeFilter: ['data-motion'] });

  stops.forEach((s, i) => s.addEventListener('click', (e) => {
    e.preventDefault();
    history.replaceState(history.state, '', `#${walls[i].id}`);
    go(i);
  }, { signal }));

  root.addEventListener('focusin', (e) => {
    const i = walls.indexOf((e.target as HTMLElement).closest<HTMLElement>('[data-wall]')!);
    if (i >= 0 && html.dataset.walk === 'on' && Math.round(goal()) !== i) go(i);
  }, { signal });

  const say = (e: Event) => {
    const tile = (e.target as HTMLElement).closest<HTMLElement>('.tile');
    const says = tile?.closest('[data-wall]')?.querySelector('[data-says]');
    if (!tile || !says) return;
    says.querySelector('b')!.textContent = tile.querySelector('.name')!.textContent;
    says.querySelector('p')!.textContent = tile.querySelector('.about')!.textContent;
  };
  root.addEventListener('pointerover', say, { signal });
  root.addEventListener('focusin', say, { signal });

  // The pane you open becomes its page.
  root.addEventListener('click', (e) => {
    const tile = (e.target as HTMLElement).closest<HTMLElement>('.tile');
    if (tile) tile.style.setProperty('view-transition-name', 'feature');
  }, { signal });

  const filter = document.querySelector<HTMLSelectElement>('[data-filter]');
  const sift = () => {
    const chapter = filter!.value;
    walls.forEach((w, i) => {
      const tiles = [...w.querySelectorAll<HTMLElement>('.tile')];
      for (const t of tiles) t.classList.toggle('off', !!chapter && t.dataset.chapter !== chapter);
      stops[i].querySelector('[data-stop-count]')!.textContent = String(tiles.filter((t) => !t.classList.contains('off')).length);
    });
    const url = new URL(location.href);
    if (chapter) url.searchParams.set('chapter', chapter);
    else url.searchParams.delete('chapter');
    history.replaceState(history.state, '', url);
  };
  if (filter) {
    filter.addEventListener('change', sift, { signal });
    const asked = new URLSearchParams(location.search).get('chapter');
    if (asked && [...filter.options].some((o) => o.value === asked)) {
      filter.value = asked;
      sift();
    }
  }

  document.addEventListener('astro:before-swap', () => {
    ac.abort();
    motion.disconnect();
    cancelAnimationFrame(raf);
    delete html.dataset.walk;
  }, { once: true });
}
