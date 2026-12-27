export const sections = [
  'home',
  'browse',
  'mods',
  'profiles',
  'doctor',
  'saves',
  'downloads',
  'settings',
] as const;
export type Section = (typeof sections)[number];

interface Route {
  section: Section | 'welcome';
  id: string | null;
}

export function parseRoute(hash: string): Route {
  const [name, id] = hash.replace(/^#\/?/, '').split('/');
  const section = name === 'welcome' ? name : (sections.find((s) => s === name) ?? 'home');
  let decoded: string | null = null;
  try {
    decoded = id ? decodeURIComponent(id) : null;
  } catch {
    // Битый адрес открывает раздел без выбранной записи.
  }
  return { section, id: decoded };
}

export const href = (section: Section | 'welcome', id?: string) =>
  `#/${section}${id ? `/${encodeURIComponent(id)}` : ''}`;

export const router = $state({ route: parseRoute(location.hash) });

window.addEventListener('hashchange', () => (router.route = parseRoute(location.hash)));

export function go(section: Section | 'welcome', id?: string) {
  location.hash = href(section, id);
}
