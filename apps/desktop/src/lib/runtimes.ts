import type { Runtime } from './api/types';
import { t } from './i18n';

export interface RuntimeChoice {
  id: string;
  runtime: Runtime;
  prepared: boolean;
  label: string;
  hint?: string;
  tone?: 'gold' | 'warning' | 'muted' | 'ok';
}

const naturalDesc = (a: string, b: string) =>
  b.localeCompare(a, undefined, { numeric: true, sensitivity: 'base' });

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
      versions.sort(
        (a, b) =>
          Number(b.proton?.preferred) - Number(a.proton?.preferred) ||
          naturalDesc(`${a.name} ${a.version}`, `${b.name} ${b.version}`),
      ),
    )
    .sort((a, b) => Number(b[0].proton?.hasSaves) - Number(a[0].proton?.hasSaves));
}

function protonName(r: Runtime) {
  const name = r.name.trim();
  const ver = r.version.trim();
  if (!ver || /\d/.test(name) || name.toLocaleLowerCase().includes(ver.toLocaleLowerCase())) {
    return name;
  }
  return `${name} ${ver}`;
}

function prefixTitle(r: Runtime) {
  const w = t.welcome;
  const raw = r.proton?.label?.trim() ?? '';
  const generic = !raw || raw === 'Префикс Elden Ring' || raw === 'Elden Ring · Steam';
  if (r.proton?.hasSaves) return generic ? w.prefixWithSaves : `${raw} · с сейвом Elden Ring`;
  return generic ? w.prefixEmpty : `${raw} · без сейва`;
}

function plainWineLabel(r: Runtime) {
  const w = t.welcome;
  const ver = r.version?.trim();
  const raw = r.name.trim();
  const ugly = /^Wine\s*·\s*(usr|bin)\b/i.test(raw);
  const base = ugly ? w.systemWine : raw || w.systemWine;
  const title = ver && !base.includes(ver) ? `${base} ${ver}` : base;
  return `${title} · ${w.plainWineTag}`;
}

/** Единый список сред запуска: для ручной установки включает неподготовленные пары Proton. */
export function runtimeChoices(
  runtimes: Runtime[],
  installationId: string,
  manual: boolean,
): RuntimeChoice[] {
  const w = t.welcome;
  const preparedList = ready(runtimes, installationId);
  if (!manual) {
    return preparedList.map((r) => ({
      id: r.id,
      runtime: r,
      prepared: true,
      label: r.kind === 'steam_proton' ? r.name : [r.name, r.version].filter(Boolean).join(' · '),
      hint: r.kind === 'steam_proton' ? w.native : undefined,
    }));
  }

  const preparedProton = preparedList
    .filter((r) => !r.plainWine)
    .map<RuntimeChoice>((r) => ({
      id: r.id,
      runtime: r,
      prepared: true,
      label: r.name,
      tone: 'ok',
    }));

  const plainWines = preparedList
    .filter((r) => r.plainWine)
    .map<RuntimeChoice>((r) => ({
      id: r.id,
      runtime: r,
      prepared: true,
      label: plainWineLabel(r),
      hint: w.wineWarning,
      tone: 'warning',
    }));

  const candidates = runtimes
    .filter((r) => r.kind === 'steam_proton' && r.prefix && r.proton && !r.proton.problem)
    .sort(
      (a, b) =>
        Number(b.proton?.hasSaves) - Number(a.proton?.hasSaves) ||
        Number(b.proton?.preferred) - Number(a.proton?.preferred) ||
        naturalDesc(protonName(a), protonName(b)),
    );

  // Считаем совпадения названий, чтобы отличить два одинаковых префикса без сырых числовых ID.
  const baseLabels = candidates.map((r) => `${protonName(r)} · ${prefixTitle(r)}`);
  const counts = new Map<string, number>();
  for (const label of baseLabels) counts.set(label, (counts.get(label) ?? 0) + 1);
  const seen = new Map<string, number>();

  const unpreparedProton: RuntimeChoice[] = candidates.map((r, index) => {
    const base = baseLabels[index];
    let label = base;
    if ((counts.get(base) ?? 0) > 1) {
      const n = (seen.get(base) ?? 0) + 1;
      seen.set(base, n);
      label = `${base} (${n})`;
    }
    const recommended = !!r.proton?.hasSaves && (!!r.proton?.preferred || index === 0);
    const hints = [
      recommended && w.recommended,
      !recommended && r.proton?.preferred && w.preferred,
      !recommended && r.proton?.hasSaves && w.saves,
      w.needsPrep,
    ].filter(Boolean);
    return {
      id: r.id,
      runtime: r,
      prepared: false,
      label,
      hint: hints.join(' · '),
      tone: recommended ? 'gold' : 'muted',
    };
  });

  return [...preparedProton, ...unpreparedProton, ...plainWines];
}
