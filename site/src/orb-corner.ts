// Which corner the orb stands in: one the page holds it in, Familiar's own, the visitor's choice,
// or, on a page whose text is a centred column, the bottom right.
const html = document.documentElement;

export function orbCorner(): string | null {
  return html.dataset.orbAt ?? html.dataset.familiarLive ?? localStorage.getItem('spatil.orb') ?? ('centred' in html.dataset ? 'bottom_right' : null);
}

export function standOrb(): void {
  const corner = orbCorner();
  if (corner) html.dataset.orb = corner;
  else delete html.dataset.orb;
}

/** Holds the orb at `corner` until called with null; it glides there and back. */
export function holdOrb(corner: string | null): void {
  const orb = document.querySelector<HTMLElement>('[data-orb].orb');
  const from = orb?.getBoundingClientRect();
  if (corner) html.dataset.orbAt = corner;
  else delete html.dataset.orbAt;
  standOrb();
  if (!orb || !from?.width || html.dataset.motion === 'reduce' || html.dataset.familiarLive) return;
  const to = orb.getBoundingClientRect();
  const [dx, dy] = [from.left - to.left, from.top - to.top];
  if (Math.hypot(dx, dy) > 1) orb.animate([{ translate: `${dx}px ${dy}px` }, { translate: '0 0' }], { duration: 420, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' });
}
