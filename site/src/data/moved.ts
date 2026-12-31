/** Addresses this site had before. Someone may have kept one, so each leads to what it is called now. */

const SHELL_KEYS = { familiar_enabled: 'orb_enabled', familiar_corner: 'orb_corner', familiar_size: 'orb_size', familiar_margin: 'orb_margin', familiar_color: 'orb_color', familiar_clock: 'orb_clock', familiar_accent: 'accent' };
const COMMANDS = { familiar_notification: 'notification', familiar_session: 'session', familiar_privacy: 'privacy', familiar_focus: 'focus_mode', familiar_alerts: 'alerts', familiar_demo_alert: 'demo_alert' };

const each = (names: Record<string, string>, at: string) => Object.fromEntries(Object.entries(names).map(([old, now]) => [at + old, at + now]));

/** Pages: the old path, and where it leads. */
export const movedPages: Record<string, string> = {
  '/docs/start/familiar/': '/docs/start/orb/',
  '/docs/build/theming-familiar/': '/docs/build/theming-orb/',
  '/features/depth-of-field/': '/atlas/?chapter=space',
};

/** Places on a page: the page as it is called now, then its old `#names` and `?chapter=` names. */
export const movedPlaces: Record<string, Record<string, string>> = {
  '/': { familiar: 'orb' },
  '/atlas/': { familiar: 'orb' },
  '/docs/start/orb/': { 'the-orb': 'what-it-shows' },
  '/docs/start/install/': { 'what-familiar-talks-to': 'what-the-control-centre-talks-to' },
  '/docs/configure/outputs/': { 'in-familiar': 'in-the-control-centre' },
  '/docs/configure/reference/': each(SHELL_KEYS, 'shell.'),
  '/docs/build/scripting/': { 'commands-familiar': 'commands-the-orb', ...each(COMMANDS, 'command-') },
};

/** The old names on the page at `path`, if it has any. */
export function placesOn(path: string): Record<string, string> | undefined {
  return movedPlaces[path.endsWith('/') ? path : `${path}/`];
}
