// Search over the Pagefind index, which only exists in a built site.

interface Hit {
  url: string;
  title: string;
  excerpt: string;
}

interface Pagefind {
  options(o: Record<string, unknown>): Promise<void>;
  debouncedSearch(q: string, o?: object, ms?: number): Promise<{ results: { data(): Promise<PagefindData> }[] } | null>;
}

interface PagefindData {
  url: string;
  excerpt: string;
  meta: { title?: string };
}

let pagefind: Promise<Pagefind | null> | null = null;

function load(): Promise<Pagefind | null> {
  pagefind ??= import(/* @vite-ignore */ `${location.origin}/pagefind/pagefind.js`)
    .then(async (pf: Pagefind) => {
      await pf.options({ excerptLength: 16 });
      return pf;
    })
    .catch(() => null);
  return pagefind;
}

async function query(q: string): Promise<Hit[] | null | 'missing'> {
  const pf = await load();
  if (!pf) return 'missing';
  const found = await pf.debouncedSearch(q, {}, 120);
  if (!found) return null;
  const data = await Promise.all(found.results.slice(0, 7).map((r) => r.data()));
  return data.map((d) => ({ url: d.url, title: d.meta.title ?? d.url, excerpt: d.excerpt }));
}

/** Wires one `[data-search]` form: an input, a status line and a result list. */
export function wireSearch(form: HTMLFormElement) {
  if (form.dataset.ready) return;
  form.dataset.ready = '1';
  const input = form.querySelector('input')!;
  const status = form.querySelector<HTMLElement>('[data-status]')!;
  const list = form.querySelector<HTMLOListElement>('[data-hits]')!;

  const clear = () => {
    list.replaceChildren();
    status.textContent = '';
    form.dataset.open = '';
  };

  input.addEventListener('input', async () => {
    const q = input.value.trim();
    if (!q) return clear();
    const hits = await query(q);
    if (hits === null || input.value.trim() !== q) return;
    form.dataset.open = '1';
    if (hits === 'missing') {
      list.replaceChildren();
      status.textContent = 'Search works in the built site: npm run build, then npm run preview.';
      return;
    }
    status.textContent = hits.length ? `${hits.length} ${hits.length === 1 ? 'page' : 'pages'}` : 'Nothing in the docs matches that.';
    list.replaceChildren(
      ...hits.map((h) => {
        const li = document.createElement('li');
        const a = document.createElement('a');
        a.href = h.url;
        const title = document.createElement('span');
        title.className = 'hit-title';
        title.textContent = h.title;
        const excerpt = document.createElement('span');
        excerpt.className = 'hit-excerpt';
        // Pagefind escapes the page text and adds only <mark>.
        excerpt.innerHTML = h.excerpt;
        a.append(title, excerpt);
        li.append(a);
        return li;
      }),
    );
  });

  form.addEventListener('submit', (e) => {
    e.preventDefault();
    list.querySelector('a')?.click();
  });

  input.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      list.querySelector('a')?.focus();
    }
  });
  list.addEventListener('keydown', (e) => {
    const links = [...list.querySelectorAll('a')];
    const at = links.indexOf(document.activeElement as HTMLAnchorElement);
    if (e.key === 'ArrowDown' && at < links.length - 1) {
      e.preventDefault();
      links[at + 1].focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      (at > 0 ? links[at - 1] : input).focus();
    }
  });
  form.addEventListener('focusout', (e) => {
    if (!form.contains(e.relatedTarget as Node)) form.dataset.open = '';
  });
  input.addEventListener('focus', () => {
    if (list.childElementCount || status.textContent) form.dataset.open = '1';
  });
}
