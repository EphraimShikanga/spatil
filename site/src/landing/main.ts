// Starts the landing on every visit to it, and stops it when the page is swapped away.
import { Landing } from './live';

let landing: Landing | null = null;

document.addEventListener('astro:page-load', () => {
  landing?.destroy();
  const root = document.querySelector<HTMLElement>('[data-landing]');
  landing = root ? new Landing(root) : null;
});
document.addEventListener('astro:before-swap', () => {
  landing?.destroy();
  landing = null;
});
