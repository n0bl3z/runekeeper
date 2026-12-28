import type { BackendError, Issue } from './api/types';
import { t } from './i18n';

interface ErrorText {
  title: string;
  body: string;
}
interface IssueText {
  title: (subject: string) => string;
  lead?: string;
  problem?: string;
  fix: string;
}

/** Текст ошибки: словарь по коду, для остальных кодов — объяснение из ядра. */
export function errorText({ code, title, fix }: BackendError): ErrorText {
  const known: Record<string, ErrorText | undefined> = t.errors.known;
  return known[code] ?? (title ? { title, body: fix ?? '' } : t.errors.known.UNKNOWN);
}

/** Подробность замечания: коды сред — словами, остальное как есть. */
export const detailText = (detail: string) =>
  (t.overhaul.runtimes as Record<string, string>)[detail] ?? detail;

export function issueText({ code, message, fix }: Issue): IssueText {
  const known: Record<string, IssueText | undefined> = t.doctor.issues;
  return known[code] ?? { title: () => message ?? code, fix: fix ?? '' };
}
