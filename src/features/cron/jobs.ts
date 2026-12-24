/**
 * Чистые правила экрана «Cron»: какие задачи показать, расписание и запуск
 * словами, знак `%` в команде. Сервер здесь не спрашивается.
 */
import type { CronJob, CronProgram, CronSummary } from "@/shared/api/models";
import { i18n } from "@/shared/i18n";

/**
 * Через сколько экран перечитывает список. Crontab меняют редко, а время
 * следующего запуска точно до минуты.
 */
export const refreshPeriodMs = 30_000;

/** Отборы в порядке показа. */
export const jobFilters = ["all", "user", "system", "disabled"] as const;
/** Отбор задач по виду. */
export type JobFilter = (typeof jobFilters)[number];

/** Готовые расписания формы; подписи лежат в `cron.preset`. */
export const presets = {
  everyFive: "*/5 * * * *",
  hourly: "0 * * * *",
  daily: "0 0 * * *",
  workdays: "0 9 * * 1-5",
  weekly: "0 0 * * 0",
  monthly: "0 0 1 * *",
  atStart: "@reboot",
} as const;

/** Подходит ли задача под отбор. */
function belongs(job: CronJob, filter: JobFilter): boolean {
  if (filter === "all") return true;
  if (filter === "disabled") return !job.enabled;
  return job.origin.kind === filter;
}

/** Сколько задач подходит под каждый отбор. */
export function countJobs(jobs: readonly CronJob[]): Record<JobFilter, number> {
  const count = (filter: JobFilter): number => jobs.filter((job) => belongs(job, filter)).length;
  return { all: count("all"), user: count("user"), system: count("system"), disabled: count("disabled") };
}

/** Откуда задача, словами. */
export function originText({ origin }: CronJob): string {
  return origin.kind === "user" ? i18n.global.t("cron.origin") : origin.path;
}

/**
 * Задачи под отбор и поиск в порядке бэкенда: свои, как они стоят в crontab,
 * затем системные по файлам. По времени запуска они не сортируются: строки
 * прыгали бы при каждом обновлении.
 */
export function visibleJobs(jobs: readonly CronJob[], query: string, filter: JobFilter): CronJob[] {
  const wanted = query.trim().toLowerCase();
  return jobs.filter((job) => belongs(job, filter)
    && [job.command, job.schedule, job.user, originText(job), summaryText(job.summary) ?? ""].some((text) => text.toLowerCase().includes(wanted)));
}

/** Перечисление по правилам языка: «6:00 и 18:00». */
function listed(items: readonly string[]): string {
  return new Intl.ListFormat(i18n.global.locale.value, { type: "conjunction" }).format(items);
}

/** Две цифры минуты. */
function twoDigits(value: number): string {
  return String(value).padStart(2, "0");
}

/** Время суток из минут от полуночи, как его пишут в crontab: в 24 часах. */
function clockTimes(times: readonly number[]): string {
  return listed(times.map((time) => `${String(Math.floor(time / 60))}:${twoDigits(time % 60)}`));
}

/** Дни недели словами: будни и выходные называются целиком. */
function weeklyText(days: readonly number[], times: string): string {
  const { t } = i18n.global;
  const key = days.join("");
  if (key === "12345") return t("cron.summary.workdays", { times });
  if (key === "06") return t("cron.summary.weekend", { times });
  // Неделя для чтения начинается с понедельника, а у cron — с воскресенья.
  const ordered = [...days].sort((left, right) => (left || 7) - (right || 7));
  return t("cron.summary.weekly", { days: listed(ordered.map((day) => t(`cron.days.${String(day)}`))), times });
}

/** Расписание словами; `null`, если словами его не описать. */
export function summaryText(summary: CronSummary): string | null {
  const { t, locale } = i18n.global;
  switch (summary.kind) {
    case "custom": return null;
    case "everyMinute": return t("cron.summary.everyMinute");
    case "atStart": return t("cron.summary.atStart");
    case "everyMinutes": return t("cron.summary.everyMinutes", { step: summary.step }, summary.step);
    case "hourly": return t("cron.summary.hourly", { minute: summary.minute });
    case "everyHours": return t("cron.summary.everyHours", { step: summary.step, minute: summary.minute }, summary.step);
    case "daily": return t("cron.summary.daily", { times: clockTimes(summary.times) });
    case "weekly": return weeklyText(summary.days, clockTimes(summary.times));
    case "monthly": return t("cron.summary.monthly", { day: summary.day, times: clockTimes(summary.times) });
    case "yearly": {
      // Год високосный: 29 февраля тоже должно назваться.
      const date = new Intl.DateTimeFormat(locale.value, { day: "numeric", month: "long", timeZone: "UTC" }).format(Date.UTC(2024, summary.month - 1, summary.day));
      return t("cron.summary.yearly", { date, times: clockTimes(summary.times) });
    }
  }
}

/**
 * Время сервера для показа. Берутся его собственные часы, а не часы
 * компьютера: по ним и запускается задача.
 */
export function serverTime(at: string): string {
  return new Intl.DateTimeFormat(i18n.global.locale.value, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", hourCycle: "h23", timeZone: "UTC" })
    .format(new Date(`${at.slice(0, 19)}Z`));
}

/** Пояс сервера: «UTC+05:30»; `null`, если часы не прочитаны. */
export function serverOffset(clock: string | null): string | null {
  return clock && `UTC${clock.slice(19).replace("Z", "+00:00")}`;
}

/** Когда запустится задача, коротко: для ячейки таблицы. */
export function runText({ run }: CronJob): string {
  const { t } = i18n.global;
  if (run.kind === "next") return serverTime(run.at);
  if (run.kind === "otherZone") return t("cron.run.otherZone", { zone: run.zone });
  if (run.kind === "skipped") return t("cron.run.skipped", { reason: t(`cron.skip.${run.skip.reason}`, { line: run.skip.line ?? "?" }) });
  return t(`cron.run.${run.kind}`);
}

/** Что стоит объяснить о выбранной задаче, абзацами; обычной задаче объяснения не нужны. */
export function explanations(job: CronJob, program: CronProgram): string[] {
  const { t } = i18n.global;
  const { run, origin } = job;
  const path = origin.kind === "system" ? origin.path : "";
  const about = (): string | null => {
    if (run.kind === "skipped") return t(`cron.skipText.${run.skip.reason}`, { path, line: run.skip.line ?? "?" });
    if (run.kind === "otherZone") return t("cron.explain.otherZone", { zone: run.zone });
    if (run.kind === "next" || run.kind === "disabled") return null;
    return t(`cron.explain.${run.kind}`);
  };
  const text = about();
  return [...(text === null ? [] : [text]), ...(cutsAtPercent(job.command, program) ? [t("cron.explain.percent")] : [])];
}

/** Знак `%`, перед которым нет обратной косой черты, и любая пара с ней. */
const percentOrEscape = /\\.|%/gsu;

/**
 * Оборвёт ли cron этого сервера команду на `%`. BusyBox понимает его буквально,
 * остальные известные программы — как конец команды.
 */
export function cutsAtPercent(command: string, program: CronProgram): boolean {
  return program !== "busybox" && (command.match(percentOrEscape)?.some((found) => found === "%") ?? false);
}

/** Та же команда, в которой cron поймёт каждый `%` буквально. */
export function escapePercent(command: string): string {
  return command.replace(percentOrEscape, (found) => (found === "%" ? "\\%" : found));
}

/** Расписание с одним пробелом между полями: так его хранит список. */
export function normalSchedule(schedule: string): string {
  return schedule.trim().split(/\s+/u).join(" ");
}
