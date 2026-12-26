/**
 * Правила экрана «Пакеты» без сервера и разметки: что стоит в каждом списке,
 * что можно сделать с пакетом и какими словами назван исход.
 */
import type { Package, PackageChange, PackageManager, PackageOutcome, PackagePlan, PackageSearch, PackageState, PlannedPackage } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";
import type { Notice } from "@/shared/lib/notice";

/** Через сколько экран перечитывает пакеты сам. */
export const refreshPeriodMs = 30_000;
/** То же, пока с пакетами кто-то работает: конец этой работы ждут. */
export const busyPeriodMs = 5_000;
/** Сколько строк таблицы показывается сразу: пакетов на сервере бывает две тысячи. */
export const pageSize = 300;
/** Короче этого запрос сервер не ищет. */
export const shortestQuery = 2;
/** Сколько имён перечисляется в сообщении. */
const namesShown = 12;

/** Какие пакеты показаны. */
export type PackageTab = "upgrades" | "installed" | "repositories";
export const packageTabs: readonly PackageTab[] = ["upgrades", "installed", "repositories"];

/** Строка таблицы: установленный пакет или найденный в репозитории. */
export interface PackageRow {
  name: string;
  description: string;
  /** Установленный пакет; `null`, если его на сервере нет. */
  installed: Package | null;
  /** Установлен не до конца. */
  unfinished: boolean;
}

/** Сколько у сервера обновлений и сколько из них закрывают уязвимости. */
export function countUpgrades(state: PackageState): { all: number; security: number } {
  const upgrades = state.packages.flatMap(({ upgrade }) => upgrade ?? []);
  return { all: upgrades.length, security: upgrades.filter(({ security }) => security).length };
}

/** Подходит ли пакет под запрос: каждое слово есть в имени или описании. */
function matches(item: Package, words: readonly string[]): boolean {
  const text = `${item.name}\n${item.description}`.toLowerCase();
  return words.every((word) => text.includes(word));
}

/** Строки выбранного списка. Обновления безопасности стоят первыми. */
export function rowsOf(state: PackageState, tab: PackageTab, query: string, found: PackageSearch | null): PackageRow[] {
  const unfinished = new Set(state.unfinished);
  if (tab === "repositories") {
    const installed = new Map(state.packages.map((item) => [item.name, item]));
    return (found?.packages ?? []).map(({ name, description }) => ({ name, description, installed: installed.get(name) ?? null, unfinished: unfinished.has(name) }));
  }
  const words = query.toLowerCase().split(/\s+/u).filter(Boolean);
  const kept = state.packages.filter((item) => (tab === "installed" || item.upgrade !== null) && matches(item, words));
  if (tab === "upgrades") kept.sort((one, other) => Number(other.upgrade?.security ?? false) - Number(one.upgrade?.security ?? false));
  return kept.map((item) => ({ name: item.name, description: item.description, installed: item, unfinished: unfinished.has(item.name) }));
}

/** Строка пакета, где бы он ни был найден; `null`, если его больше нигде нет. */
export function rowNamed(state: PackageState, name: string, found: PackageSearch | null): PackageRow | null {
  const installed = state.packages.find((item) => item.name === name) ?? null;
  const known = installed ?? found?.packages.find((item) => item.name === name);
  return known ? { name, description: known.description, installed, unfinished: state.unfinished.includes(name) } : null;
}

/** Что можно сделать с пакетом. Удержанный не обновляется, пока его удерживают. */
export function changesOf({ name, installed }: PackageRow): PackageChange[] {
  if (!installed) return [{ kind: "install", name }];
  return [...(installed.upgrade && !installed.held ? [{ kind: "upgrade", name } as const] : []), { kind: "remove", name }];
}

/** Имя пакета, о котором изменение; пусто, если оно не об одном. */
export function changeName(change: PackageChange): string {
  return "name" in change ? change.name : "";
}

/** Название изменения: «Установка nginx». */
export function changeTitle(change: PackageChange): string {
  return i18n.global.t(`packages.change.${change.kind}`, { name: changeName(change) });
}

/** Пакеты, которые план удаляет, хотя пользователь их не называл. */
export function unasked(change: PackageChange, plan: PackagePlan): PlannedPackage[] {
  return plan.removals.filter(({ name }) => !(change.kind === "remove" && change.name === name));
}

/** Может ли согласие стоить дорого: уйдут неназванные пакеты или доступ к серверу. */
export function isRisky(change: PackageChange, plan: PackagePlan): boolean {
  return plan.accessUnknown || unasked(change, plan).length > 0;
}

/** Есть ли что выполнять. Довести установку до конца можно и без видимых изменений. */
export function isEmpty(change: PackageChange, plan: PackagePlan): boolean {
  return change.kind !== "finish" && !plan.lines.length;
}

/** Ставится ли пакет заново той же версии: так чинят недоустановленный. */
export function isReinstalled({ from, to }: PlannedPackage): boolean {
  return from !== null && from === to;
}

/** Часть плана, которую показывают отдельным списком. */
export type PlanPart = "removals" | "installs" | "upgrades" | "reinstalls";

/** Части плана в порядке важности; пустых нет. */
export function partsOf(plan: PackagePlan): { kind: PlanPart; packages: PlannedPackage[] }[] {
  const parts: { kind: PlanPart; packages: PlannedPackage[] }[] = [
    { kind: "removals", packages: plan.removals },
    { kind: "installs", packages: plan.installs },
    { kind: "upgrades", packages: plan.upgrades.filter((item) => !isReinstalled(item)) },
    { kind: "reinstalls", packages: plan.upgrades.filter(isReinstalled) },
  ];
  return parts.filter(({ packages }) => packages.length);
}

/** Имена через запятую; длинный список обрывается числом остальных. */
export function listNames(names: readonly string[]): string {
  const shown = names.slice(0, namesShown).join(", ");
  const rest = names.length - namesShown;
  return rest > 0 ? i18n.global.t("packages.outcome.andMore", { names: shown, count: rest }) : shown;
}

/** Абзацы о новых файлах настроек. Говорить не о чем, если пакеты не обновлялись. */
function settingsLines(plan: PackagePlan, files: readonly string[] | null): string[] {
  const { t } = i18n.global;
  if (files === null) return plan.upgrades.length ? [t("packages.outcome.settingsUnknown")] : [];
  return files.length ? [t("packages.outcome.newSettings", { files: listNames(files) })] : [];
}

/** Что сделано, если план выполнен. */
function doneText(change: PackageChange, plan: PackagePlan, manager: PackageManager | null): string {
  const { t } = i18n.global;
  if (change.kind === "upgradeAll" || change.kind === "upgradeSecurity") return t(`packages.outcome.${change.kind}`, { count: plan.upgrades.length }, plan.upgrades.length);
  // apk ставит пакет заново и снимает с него пометку, но упавший установочный
  // сценарий не повторяет: сказать «доведена до конца» было бы неправдой.
  const again = plan.upgrades.filter(isReinstalled).map(({ name }) => name);
  if (change.kind === "finish" && manager === "apk" && again.length) return t("packages.outcome.finishWithoutScript", { names: listNames(again) });
  return t(`packages.outcome.${change.kind}`, { name: changeName(change) });
}

/** Исход изменения словами. */
export function outcomeNotice(change: PackageChange, plan: PackagePlan, outcome: PackageOutcome, manager: PackageManager | null): Notice {
  const { t } = i18n.global;
  const title = changeTitle(change);
  /** Ответ сервера отдельным абзацем. */
  const told = (detail: string): string[] => (detail ? [`${t("operations.serverMessage")}: ${detail}`] : []);
  switch (outcome.status) {
    case "done": {
      const others = unasked(change, plan).map(({ name }) => name);
      return {
        failed: false,
        text: [
          doneText(change, plan, manager),
          ...(others.length ? [t("packages.outcome.alsoRemoved", { names: listNames(others) })] : []),
          ...settingsLines(plan, outcome.newSettings),
        ],
      };
    }
    case "partly":
      return {
        failed: true,
        text: [
          outcome.remaining.length ? t("packages.outcome.partly", { change: title, names: listNames(outcome.remaining) }) : t("packages.outcome.partlyUnnamed", { change: title }),
          ...settingsLines(plan, outcome.newSettings ?? []),
          ...told(outcome.detail),
        ],
      };
    case "continues":
      return { failed: false, text: [t("packages.outcome.continues", { change: title })] };
    case "unknown":
      return { failed: true, text: [t("packages.outcome.unknown", { change: title }), ...told(outcome.detail)] };
  }
}
