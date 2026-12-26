/**
 * Правила экрана «Обновления безопасности» без сервера и разметки: что сказать об
 * исправлениях, о чём предупредить и что помешает автоматическим обновлениям.
 */
import type { AutoProblem, AutoUpdates, AutoUpdatesOutcome, OutdatedProgram, OutdatedPrograms, ReleaseSupport, SecurityState } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";

/** Через сколько экран перечитывает состояние сам: чтение запускает менеджер пакетов. */
export const refreshPeriodMs = 60_000;
/** Сколько строк списка показывается сразу. */
export const pageSize = 50;
/** Сколько файлов программы названо в строке. */
export const filesShown = 3;
/** Программа, которая ставит обновления в APT. */
export const autoUpdatesPackage = "unattended-upgrades";

const daySeconds = 86_400;
/** Списки старше этого о новых исправлениях не знают. */
const listsLimitDays = 7;
/** Живой источник исправлений меняется раз в день-два. */
const sourceLimitDays = 30;

/** Главный ответ экрана. */
export type Verdict = "waiting" | "none" | "untold" | "noLists" | "noSource" | "unread" | "unsupported" | "noManager";

/** Что сказать об исправлениях: «нет» — только если на это есть основания. */
export function verdictOf({ manager, managerName, updates }: SecurityState): Verdict {
  if (!manager || !updates) return managerName ? "unsupported" : "noManager";
  if (updates.answer !== "known") return updates.answer;
  return updates.fixes.length ? "waiting" : "none";
}

/** Есть ли что поставить: удержанные пакеты сами не обновляются. */
export function canInstall({ updates }: SecurityState): boolean {
  return updates?.fixes.some(({ held }) => !held) ?? false;
}

/** Не загружал ли сервер списки слишком давно. По часам сервера; без них неизвестно. */
export function areListsOld({ updates, now }: SecurityState): boolean {
  return now !== null && updates?.listsUpdatedAt != null && now - updates.listsUpdatedAt > listsLimitDays * daySeconds;
}

/**
 * Перестал ли источник исправлений меняться. Сравнивается с днём загрузки списков,
 * а не с сегодняшним: что было с источником после неё, сервер не знает.
 */
export function isSourceSilent({ updates }: SecurityState): boolean {
  return updates?.listsUpdatedAt != null && updates.sourceChangedAt !== null && updates.listsUpdatedAt - updates.sourceChangedAt > sourceLimitDays * daySeconds;
}

/** Идёт ли поддержка выпуска: обычная, продлённая или уже никакая; `null` — сервер не знает. */
export type SupportStage = "current" | "extended" | "over";

/** Чем сказать о сроке поддержки. Последний день ещё входит в срок. */
export function supportStage({ ends, extendedEnds }: ReleaseSupport, now: number | null): SupportStage | null {
  if (!ends || now === null) return null;
  const today = new Date(now * 1000).toISOString().slice(0, 10);
  if (today <= ends) return "current";
  return extendedEnds && today <= extendedEnds ? "extended" : "over";
}

/** Помеха автоматическим обновлениям словами. */
export function problemText(problem: AutoProblem): string {
  return i18n.global.t(`security.auto.problem.${problem.kind}`, { name: problem.kind === "timerOff" ? problem.name : "" });
}

/** Что программа пропустит, хотя и работает; если она не ставит ничего, об этом говорит помеха. */
export function limitTexts({ problems, skippedSources, skippedPackages, onlyPackages }: AutoUpdates): string[] {
  const { t } = i18n.global;
  const excluded = problems.some(({ kind }) => kind === "sourcesExcluded");
  return [
    ...(skippedSources.length && !excluded ? [t("security.auto.limit.sources", { names: skippedSources.join(", ") })] : []),
    ...(skippedPackages.length ? [t("security.auto.limit.skipped", { names: skippedPackages.join(", ") })] : []),
    ...(onlyPackages.length ? [t("security.auto.limit.only", { names: onlyPackages.join(", ") })] : []),
  ];
}

/** Мешают ли обновлениям настройки, которые может исправить само приложение. */
export function canSwitchOn({ installed, problems }: AutoUpdates): boolean {
  return installed && problems.some(({ kind }) => kind === "switchedOff" || kind === "periodicOff" || kind === "listsOff");
}

/** Итог включения или выключения: по прочитанному состоянию, а не по записи. */
export function autoNotice(enabled: boolean, outcome: AutoUpdatesOutcome): Notice {
  const { t } = i18n.global;
  if (outcome.status === "unknown") return { failed: true, text: [t("security.auto.outcome.unknown"), ...(outcome.detail ? [`${t("operations.serverMessage")}: ${outcome.detail}`] : [])] };
  const { autoUpdates, overriddenBy } = outcome;
  const settled = enabled ? !canSwitchOn(autoUpdates) : !autoUpdates.switchedOn;
  if (!settled) return { failed: true, text: [overriddenBy ? t(`security.auto.outcome.${enabled ? "onOverridden" : "offOverridden"}`, { file: overriddenBy }) : t(`security.auto.outcome.${enabled ? "onLost" : "offLost"}`)] };
  if (!enabled) return { failed: false, text: [t("security.auto.outcome.off")] };
  // Настройки записаны, но без программы или расписания ставить некому.
  if (autoUpdates.problems.length) return { failed: true, text: [t("security.auto.outcome.onBlocked"), ...autoUpdates.problems.map(problemText)] };
  return { failed: false, text: [t("security.auto.outcome.on")] };
}

/** Порядок владельцев: сначала то, что можно перезапустить отсюда. */
const ownerOrder = { service: 0, other: 1, session: 2, system: 3 } as const;

/** Программы со старыми файлами: сначала службы, внутри — по имени. */
export function orderedPrograms({ programs }: OutdatedPrograms): OutdatedProgram[] {
  /** Имя, под которым программа стоит в списке. */
  const title = ({ owner, name }: OutdatedProgram): string => (owner.kind === "service" ? owner.unit.name : name);
  return [...programs].sort((one, other) => ownerOrder[one.owner.kind] - ownerOrder[other.owner.kind] || title(one).localeCompare(title(other)));
}

/** Файлы программы: первые названы, остальные посчитаны. */
export function filesText({ files }: OutdatedProgram): string {
  const named = files.slice(0, filesShown).join(", ");
  const rest = files.length - filesShown;
  return rest > 0 ? i18n.global.t("security.outdated.moreFiles", { names: named, count: rest }) : named;
}
