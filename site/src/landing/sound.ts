// Chapter 7: two loops, each heard from where its pane stands. The gain, pan and low-pass come
// from Spatil's own spatial-audio maths through the wasm; Web Audio only plays them.
import type { Landing } from './live';
import { toast } from './memory';

const html = document.documentElement;
/** The loops' tempo: eighth notes at 96 beats a minute. */
const STEP = 60 / 96 / 2;
const AHEAD = 0.15;
/** How quickly a voice follows its pane, s. */
const GLIDE = 0.05;
const MASTER = 0.5;
const PLUCK = [57, 60, 64, 67, 69, 67, 64, 60];

interface Chain {
  input: GainNode;
  filter: BiquadFilterNode;
  gain: GainNode;
  pan: StereoPannerNode;
}

const hz = (midi: number) => 440 * 2 ** ((midi - 69) / 12);

export function wireSound(l: Landing): void {
  const s = l.spatil!;
  const signal = l.ac.signal;
  const els = l.els;
  const panes = ['loop-a', 'loop-b'].map((key) => els.findIndex((el) => el.dataset.key === key));
  const owner = els.findIndex((el) => el.dataset.slug === 'spatial-audio');
  if (owner < 0 || panes.some((i) => i < 0)) return;
  const chapter = Number(els[owner].dataset.chapter);
  const play = els[owner].querySelector<HTMLButtonElement>('[data-try]')!;
  const chip = l.root.querySelector<HTMLButtonElement>('[data-preview-for="spatial-audio"]');
  const ids = Uint32Array.from(panes);
  let ctx: AudioContext | null = null;
  let master: GainNode | null = null;
  let chains: Chain[] = [];
  let noise: AudioBuffer | null = null;
  let timer = 0;
  let step = 0;
  let next = 0;

  const chain = (a: AudioContext, out: AudioNode): Chain => {
    const input = a.createGain();
    const filter = a.createBiquadFilter();
    filter.type = 'lowpass';
    const gain = a.createGain();
    const pan = a.createStereoPanner();
    input.connect(filter).connect(gain).connect(pan).connect(out);
    return { input, filter, gain, pan };
  };

  // Loop A: a plucked triangle arpeggio. Loop B: a low thump on the beat and a hiss between.
  const schedule = () => {
    const a = ctx!;
    while (next < a.currentTime + AHEAD) {
      const t = next;
      const pluck = a.createOscillator();
      const env = a.createGain();
      pluck.type = 'triangle';
      pluck.frequency.value = hz(PLUCK[step % PLUCK.length]);
      env.gain.setValueAtTime(0.0001, t);
      env.gain.exponentialRampToValueAtTime(0.5, t + 0.005);
      env.gain.exponentialRampToValueAtTime(0.0001, t + 0.4);
      pluck.connect(env).connect(chains[0].input);
      pluck.start(t);
      pluck.stop(t + 0.42);
      if (step % 2 === 0) {
        const thump = a.createOscillator();
        const body = a.createGain();
        thump.frequency.setValueAtTime(110, t);
        thump.frequency.exponentialRampToValueAtTime(45, t + 0.18);
        body.gain.setValueAtTime(0.0001, t);
        body.gain.exponentialRampToValueAtTime(0.9, t + 0.004);
        body.gain.exponentialRampToValueAtTime(0.0001, t + 0.3);
        thump.connect(body).connect(chains[1].input);
        thump.start(t);
        thump.stop(t + 0.32);
      } else {
        const hiss = a.createBufferSource();
        const high = a.createBiquadFilter();
        const env2 = a.createGain();
        hiss.buffer = noise;
        high.type = 'highpass';
        high.frequency.value = 6000;
        env2.gain.setValueAtTime(0.0001, t);
        env2.gain.exponentialRampToValueAtTime(0.25, t + 0.003);
        env2.gain.exponentialRampToValueAtTime(0.0001, t + 0.09);
        hiss.connect(high).connect(env2).connect(chains[1].input);
        hiss.start(t);
        hiss.stop(t + 0.1);
      }
      next += STEP;
      step++;
    }
  };

  const steer = () => {
    const v = s.voices(ids);
    panes.forEach((i, k) => {
      const [gain, pan, cutoff] = [v[k * 3], v[k * 3 + 1], v[k * 3 + 2]];
      const el = els[i];
      el.querySelector<HTMLElement>('[data-level]')!.style.width = `${Math.round(gain * 100)}%`;
      el.querySelector<HTMLElement>('[data-pan]')!.style.left = `${Math.round(((pan + 1) / 2) * 100)}%`;
      if (!ctx || !chains[k]) return;
      const at = ctx.currentTime;
      chains[k].gain.gain.setTargetAtTime(gain, at, GLIDE);
      chains[k].pan.pan.setTargetAtTime(pan, at, GLIDE);
      chains[k].filter.frequency.setTargetAtTime(Math.min(cutoff, ctx.sampleRate / 2), at, GLIDE);
    });
  };

  const playing = () => timer !== 0;
  const label = (on: boolean) => {
    play.textContent = on ? 'Stop' : 'Play';
    play.setAttribute('aria-pressed', String(on));
    chip?.setAttribute('aria-pressed', String(on));
    for (const i of panes) els[i].classList.toggle('playing', on);
  };
  const start = async () => {
    if (html.dataset.sound === 'off') return toast(l, 'Sound is off. Turn it on in the menu: press the clock.');
    if (!ctx) {
      ctx = new AudioContext();
      master = ctx.createGain();
      master.gain.value = MASTER;
      master.connect(ctx.destination);
      noise = ctx.createBuffer(1, ctx.sampleRate * 0.2, ctx.sampleRate);
      const d = noise.getChannelData(0);
      for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
      chains = panes.map(() => chain(ctx!, master!));
    }
    await ctx.resume();
    steer();
    next = ctx.currentTime + 0.05;
    step = 0;
    timer = window.setInterval(schedule, 25);
    schedule();
    label(true);
  };
  const stop = () => {
    if (!playing()) return;
    clearInterval(timer);
    timer = 0;
    void ctx?.suspend();
    label(false);
  };

  play.addEventListener('click', () => (playing() ? stop() : void start()), { signal });
  l.onFrame.push(() => l.track.current() === chapter && steer());
  l.onChapter.push((n) => {
    if (n !== chapter) stop();
    else steer();
  });
  document.addEventListener('visibilitychange', () => document.hidden && stop(), { signal });
  new MutationObserver(() => html.dataset.sound === 'off' && stop()).observe(html, { attributes: true, attributeFilter: ['data-sound'] });
  signal.addEventListener('abort', () => {
    stop();
    void ctx?.close();
  });
}
