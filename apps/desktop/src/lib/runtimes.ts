import type { Runtime } from './api/types';

/** У Steam конкретный Proton выбирается по свойствам игры, в ручном режиме — здесь. */
export function ready(runtimes: Runtime[], installationId: string) {
  const seen = new Set<string>();
  return runtimes
    .filter((r) => {
      if (r.unavailable?.[installationId] || ['missing', 'unsupported'].includes(r.status))
        return false;
      if (r.kind !== 'steam_proton' || !r.prefix) return true;
      if (seen.has(r.prefix)) return false;
      seen.add(r.prefix);
      return true;
    })
    .sort((a, b) => Number(!!a.plainWine) - Number(!!b.plainWine));
}

export function protonGroups(runtimes: Runtime[]) {
  const groups = new Map<string, Runtime[]>();
  for (const r of runtimes) {
    if (!r.prefix || !r.proton || r.proton.problem) continue;
    const versions = groups.get(r.prefix) ?? [];
    versions.push(r);
    groups.set(r.prefix, versions);
  }
  return [...groups.values()]
    .map((versions) =>
      versions.sort((a, b) => Number(b.proton?.preferred) - Number(a.proton?.preferred)),
    )
    .sort((a, b) => Number(b[0].proton?.hasSaves) - Number(a[0].proton?.hasSaves));
}
