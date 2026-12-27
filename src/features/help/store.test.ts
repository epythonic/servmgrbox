/** Проверки хранилища справки: открытие, возврат на прежнее место, загрузка статей и её сбой. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";

/** Что загрузится: статьи или ошибка. */
const source = { broken: false, loads: 0 };

/** Чистое хранилище. */
async function setup() {
  vi.resetModules();
  vi.doMock("./articles/ru", () => {
    source.loads += 1;
    if (source.broken) throw new Error("no such chunk");
    return { articles: { start: [] } };
  });
  vi.doMock("./articles/en", () => ({ articles: { start: [] } }));
  setActivePinia(createPinia());
  const { useHelp } = await import("./store");
  return useHelp();
}

beforeEach(() => {
  source.broken = false;
  source.loads = 0;
});

describe("the help", () => {
  it("opens an article, and the same request closes it", async () => {
    const help = await setup();
    help.toggle("services");
    expect([help.open, help.place.article]).toEqual([true, "services"]);
    help.toggle("firewall");
    expect([help.open, help.place.article, help.history.length]).toEqual([true, "firewall", 0]);
    help.toggle("firewall");
    expect(help.open).toBe(false);
  });

  it("returns to where the reading stopped", async () => {
    const help = await setup();
    help.ask("services");
    help.go("root", 320);
    help.go("root", 10);
    help.go(null, 40);
    expect(help.history).toHaveLength(2);
    help.back();
    expect(help.place).toEqual({ article: "root", scroll: 40 });
    help.back();
    expect(help.place).toEqual({ article: "services", scroll: 320 });
    help.back();
    expect(help.place.article).toBe("services");
  });

  it("loads each language once", async () => {
    const help = await setup();
    await help.load("ru");
    await help.load("ru");
    expect(source.loads).toBe(1);
    await help.load("en");
    expect(Object.keys(help.loaded).sort()).toEqual(["en", "ru"]);
  });

  it("says why the articles did not load and stays usable", async () => {
    source.broken = true;
    const help = await setup();
    help.ask("start");
    await help.load("ru");
    expect(help.failure).not.toBeNull();
    expect(help.loaded.ru).toBeUndefined();
    await help.load("en");
    expect(help.failure).toBeNull();
  });
});
