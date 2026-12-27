/** Проверки сводки строки операций: что в ней главное и когда видно фоновое чтение. */
import { describe, expect, it } from "vitest";
import type { Operation } from "@/shared/lib/operation-queue";
import { backgroundQuietMs, showsInBar, summarize } from "./operations";

/** Операция, начатая в момент `startedAt`; без него она ещё ждёт очереди. */
function operation(command: string, kind: Operation["kind"], startedAt?: number, background = false): Operation {
  return { id: command, command, kind, serverId: "a", state: startedAt === undefined ? "queued" : "running", createdAt: startedAt ?? 0, startedAt, cancelling: false, ...(background ? { background } : {}) };
}

describe("operation summary", () => {
  it("stays quiet while a background read is short", () => {
    const refresh = operation("get_overview", "read", 1000, true);
    expect(summarize([refresh], 1000)).toEqual({ main: null, running: 0, queued: 0 });
    expect(summarize([refresh], 1000 + backgroundQuietMs - 1)).toEqual({ main: null, running: 0, queued: 0 });
  });

  it("shows a background read that has been running for too long", () => {
    const refresh = operation("get_overview", "read", 1000, true);
    expect(summarize([refresh], 1000 + backgroundQuietMs)).toEqual({ main: refresh, running: 1, queued: 0 });
    expect(showsInBar(refresh, 1000 + backgroundQuietMs)).toBe(true);
  });

  it("never shows the inventory the app reads by itself", () => {
    const inventory = operation("read_inventory_part", "read", 1000, true);
    expect(showsInBar(inventory, 1000 + backgroundQuietMs)).toBe(false);
    expect(showsInBar({ ...inventory, background: false }, 1000)).toBe(true);
  });

  it("counts the action next to a background read as before", () => {
    const refresh = operation("get_overview", "read", 1000, true);
    const restart = operation("signal_process", "action", 900);
    const waiting = operation("run_package_change", "long");
    expect(summarize([refresh, restart, waiting], 1500)).toEqual({ main: restart, running: 1, queued: 1 });
    // Затянувшееся обновление входит в счёт, но главной остаётся действие.
    expect(summarize([refresh, restart, waiting], 9000)).toEqual({ main: restart, running: 2, queued: 1 });
  });

  it("treats a read the user asked for as before", () => {
    const list = operation("list_services", "read", 1000);
    expect(summarize([list], 1000)).toEqual({ main: list, running: 1, queued: 0 });
    const waiting = operation("signal_process", "action");
    expect(summarize([waiting], 0)).toEqual({ main: waiting, running: 0, queued: 1 });
  });
});
