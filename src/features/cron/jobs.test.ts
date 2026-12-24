/** Проверки чистых правил экрана «Cron»: слова расписания и запуска, отбор и знак `%`. */
import { beforeEach, describe, expect, it } from "vitest";
import type { CronJob, CronRun, CronSkipReason, CronSummary } from "@/shared/api/models";
import { setLanguage } from "@/shared/i18n";
import { countJobs, cutsAtPercent, escapePercent, explanations, runText, serverOffset, serverTime, summaryText, visibleJobs } from "./jobs";

/** Задача пользователя, изменённая по `change`. */
function job(change: Partial<CronJob> = {}): CronJob {
  return { id: "user:1:0", origin: { kind: "user" }, user: "root", schedule: "0 9 * * *", summary: { kind: "daily", times: [540] }, command: "/backup", enabled: true, run: { kind: "unknown" }, ...change };
}

const skips: CronSkipReason[] = ["busyBox", "fileName", "owner", "writable", "executable", "hardLinks", "noUser", "badLine", "carriageReturn", "noNewline"];

beforeEach(() => { setLanguage("ru"); });

describe("cron words", () => {
  it("describes schedules in both languages", () => {
    const cases: [CronSummary, string, string][] = [
      [{ kind: "everyMinute" }, "каждую минуту", "every minute"],
      [{ kind: "everyMinutes", step: 2 }, "каждые 2 минуты", "every 2 minutes"],
      [{ kind: "everyMinutes", step: 5 }, "каждые 5 минут", "every 5 minutes"],
      [{ kind: "hourly", minute: 5 }, "каждый час, на 5-й минуте", "every hour, at minute 5"],
      [{ kind: "everyHours", step: 4, minute: 0 }, "каждые 4 часа, на 0-й минуте", "every 4 hours, at minute 0"],
      [{ kind: "daily", times: [390, 1110] }, "каждый день в 6:30 и 18:30", "every day at 6:30 and 18:30"],
      [{ kind: "weekly", days: [1, 2, 3, 4, 5], times: [540] }, "по будням в 9:00", "on weekdays at 9:00"],
      [{ kind: "weekly", days: [0, 6], times: [540] }, "по выходным в 9:00", "on weekends at 9:00"],
      [{ kind: "weekly", days: [0, 3], times: [0] }, "по средам и воскресеньям в 0:00", "on Wednesdays and Sundays at 0:00"],
      [{ kind: "monthly", day: 1, times: [0] }, "1-го числа каждого месяца в 0:00", "on day 1 of every month at 0:00"],
      [{ kind: "yearly", month: 2, day: 29, times: [0] }, "каждый год 29 февраля в 0:00", "every year on February 29 at 0:00"],
      [{ kind: "atStart" }, "при запуске cron", "when cron starts"],
    ];
    for (const [summary, russian, english] of cases) {
      setLanguage("ru");
      expect(summaryText(summary)).toBe(russian);
      setLanguage("en");
      expect(summaryText(summary)).toBe(english);
    }
    expect(summaryText({ kind: "custom" })).toBeNull();
  });

  it("shows the clock of the server and not of this computer", () => {
    setLanguage("en");
    expect(serverTime("2026-12-27T00:00:00+05:30")).toBe("Sun, Dec 27, 00:00");
    expect(serverOffset("2026-12-24T12:00:00+05:30")).toBe("UTC+05:30");
    expect(serverOffset(null)).toBeNull();
  });

  it("says in both languages why a job will not run", () => {
    const system = { kind: "system", path: "/etc/cron.d/x", line: 4 } as const;
    for (const language of ["ru", "en"] as const) {
      setLanguage(language);
      const texts = skips.flatMap((reason) => {
        const skipped = job({ origin: system, run: { kind: "skipped", skip: { reason, line: 7 } } });
        const long = explanations(skipped, "debian").join(" ");
        expect(long, reason).toContain("/etc/cron.d/x");
        return [runText(skipped), long];
      });
      expect(new Set(texts).size).toBe(skips.length * 2);
      for (const text of texts) {
        expect(text).not.toMatch(/cron\.skip|[{}]/u);
        expect(/[а-яё]/iu.test(text), text).toBe(language === "ru");
      }
    }
    expect(runText(job({ run: { kind: "skipped", skip: { reason: "badLine", line: 7 } } }))).toContain("7");
  });

  it("explains only what is unusual", () => {
    const of = (run: CronRun): number => explanations(job({ run }), "debian").length;
    expect(of({ kind: "next", at: "2026-12-27T00:00:00+00:00" })).toBe(0);
    expect(of({ kind: "disabled" })).toBe(0);
    for (const run of [{ kind: "atStart" }, { kind: "never" }, { kind: "unknown" }, { kind: "otherZone", zone: "Asia/Tokyo" }] satisfies CronRun[]) {
      expect(of(run), run.kind).toBe(1);
    }
    expect(explanations(job({ command: "date +%F", run: { kind: "disabled" } }), "cronie")).toHaveLength(1);
  });
});

describe("cron list", () => {
  const jobs = [
    job({ id: "a", command: "/Backup" }),
    job({ id: "b", command: "/rotate", enabled: false, run: { kind: "disabled" }, summary: { kind: "weekly", days: [0], times: [0] }, schedule: "@weekly" }),
    job({ id: "c", command: "/sys", origin: { kind: "system", path: "/etc/cron.d/php", line: 1 }, user: "www-data" }),
  ];
  /** Идентификаторы показанных задач. */
  const shown = (query: string, filter: Parameters<typeof visibleJobs>[2] = "all"): string => visibleJobs(jobs, query, filter).map(({ id }) => id).join("");

  it("filters and searches without changing the order", () => {
    expect(countJobs(jobs)).toEqual({ all: 3, user: 2, system: 1, disabled: 1 });
    expect([shown("", "user"), shown("", "system"), shown("", "disabled")]).toEqual(["ab", "c", "b"]);
    expect([shown(" backup "), shown("@WEEKLY"), shown("php"), shown("www"), shown("воскресеньям"), shown("zzz")]).toEqual(["a", "b", "c", "c", "b", ""]);
    expect(shown("backup", "system")).toBe("");
  });
});

describe("percent sign", () => {
  it("is noticed only where cron cuts the command", () => {
    for (const program of ["debian", "cronie", "other"] as const) {
      expect(cutsAtPercent("tar $(date +%F)", program)).toBe(true);
      expect(cutsAtPercent("tar $(date +\\%F)", program)).toBe(false);
      // Обратная черта сама закрыта другой, и знак снова обрывает команду.
      expect(cutsAtPercent("echo \\\\%", program)).toBe(true);
    }
    expect(cutsAtPercent("tar $(date +%F)", "busybox")).toBe(false);
  });

  it("is escaped once", () => {
    const escaped = escapePercent("a%b \\% \\\\% %%");
    expect(escaped).toBe("a\\%b \\% \\\\\\% \\%\\%");
    expect(escapePercent(escaped)).toBe(escaped);
    expect(cutsAtPercent(escaped, "debian")).toBe(false);
  });
});
