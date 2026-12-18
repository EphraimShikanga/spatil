// The scripting reference's consoles: each example is a line to edit, and shows the JSON Spatil
// would receive, parsed by the same code as `spatil msg`.
import { loadSpatil } from '../landing/wasm';

let parse: Promise<(line: string) => string> | null = null;
const parser = () => (parse ??= loadSpatil().then(({ mod }) => (line: string) => mod.command_json(line)));

const PREFIX = /^\s*spatil\s+msg\s+/;

function shown(json: string): string {
  const all = JSON.parse(json) as Record<string, unknown>;
  return JSON.stringify(Object.fromEntries(Object.entries(all).filter(([, v]) => v !== null && !(Array.isArray(v) && v.length === 0))));
}

export function ipcConsoles() {
  const root = document.querySelector<HTMLElement>('[data-ipc-known]');
  if (!root) return;
  const known = new Set(JSON.parse(root.dataset.ipcKnown!) as string[]);
  for (const form of root.querySelectorAll<HTMLFormElement>('form[data-ipc-example]')) {
    const input = form.querySelector('input')!;
    const out = form.querySelector<HTMLElement>('[data-ipc-wire]')!;
    const say = (text: string, error = false) => {
      out.firstElementChild!.textContent = text;
      out.classList.toggle('error', error);
    };
    const update = async () => {
      const line = input.value;
      const words = line.replace(PREFIX, '');
      if (!PREFIX.test(line) && !line.trim().startsWith('{')) return say('Start the line with spatil msg, or write the JSON itself.', true);
      let json: string;
      try {
        json = (await parser())(words);
      } catch {
        return say('The parser could not load in this browser.', true);
      }
      if (input.value !== line) return;
      const cmd = JSON.parse(json) as { error?: string; command?: string };
      if (cmd.error) return say(cmd.error, true);
      if (!known.has(cmd.command!)) return say(`${cmd.command} is not a command Spatil knows.`, true);
      say(shown(json));
    };
    input.addEventListener('focus', () => void parser(), { once: true });
    input.addEventListener('input', update);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      update();
    });
  }
}
