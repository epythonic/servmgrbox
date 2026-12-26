/** Проверки нижней панели: выбранная вкладка, вид, высота и вопрос о закрытии. */
import { createPinia, setActivePinia } from "pinia";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useSettings } from "@/features/settings/store";
import { useTerminals } from "@/features/terminal/store";
import { openConfirm } from "@/shared/ui/confirm";
import { minDockHeight, useDock } from "./dock";

const terminals = vi.hoisted(() => ({
  startTerminal: vi.fn(() => Promise.resolve({ sessionId: "", serverId: "" })),
  readTerminalJob: vi.fn<() => Promise<{ state: string; name?: string }>>(),
  closeTerminal: vi.fn(),
}));
vi.mock("@/shared/api/terminals", () => terminals);
vi.mock("@/shared/api/logs", () => ({ startLogStream: vi.fn(() => new Promise(() => undefined)), closeLogStream: vi.fn() }));
vi.mock("@/shared/api/operations", () => ({ cancelRead: vi.fn() }));
vi.mock("@/shared/api/window", () => ({ setZoom: vi.fn(() => Promise.resolve()) }));

/** Даёт обещаниям разойтись. */
const settle = (): Promise<void> => new Promise((resolve) => { setTimeout(resolve, 0); });

describe("dock", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    terminals.readTerminalJob.mockResolvedValue({ state: "idle" });
    setActivePinia(createPinia());
  });

  /** Имена вкладок по порядку. */
  const titles = (dock: ReturnType<typeof useDock>): string[] => dock.tabs.map(dock.titleOf);

  it("returns to the tab that was shown before the closed one", async () => {
    const dock = useDock();
    dock.add("a", "terminal");
    dock.add("b", "logs");
    dock.add("a", "terminal");
    const [first, second, third] = dock.tabs.map(({ id }) => id);
    expect(new Set(titles(dock)).size).toBe(3);
    dock.select(first ?? "");
    dock.select(third ?? "");
    await dock.close(third ?? "");
    expect(dock.activeId).toBe(first);
    await dock.close(first ?? "");
    expect(dock.activeId).toBe(second);
    dock.toggle();
    expect(dock.visible).toBe(false);
    await dock.close(second ?? "");
    expect([dock.tabs.length, dock.activeId, dock.visible]).toEqual([0, null, false]);
    // Новая вкладка открывается в раскрытой панели.
    dock.add("a", "logs");
    expect(dock.visible).toBe(true);
  });

  it("finds the tab of a server by what it shows", () => {
    const dock = useDock();
    dock.add("a", "logs", { kind: "logs", container: "web" });
    dock.add("a", "logs");
    expect(dock.existing("a", "logs")?.id).toBe(dock.activeId);
    expect(dock.existing("a", "logs", { kind: "logs", container: "web" })?.id).toBe(dock.tabs[0]?.id);
    expect(dock.existing("b", "logs", { kind: "logs", container: "web" })).toBeNull();
    expect(dock.existing("a", "terminal")).toBeNull();
    expect([dock.countOf("a", "logs"), dock.countOf("a", "terminal")]).toEqual([2, 0]);
  });

  it("closes only the tabs of one server", () => {
    const dock = useDock();
    dock.add("a", "terminal");
    dock.add("b", "terminal");
    dock.closeServer("b");
    expect(dock.tabs.map(({ serverId }) => serverId)).toEqual(["a"]);
    expect(dock.active?.serverId).toBe("a");
  });

  it("asks once before it interrupts a program", async () => {
    const dock = useDock();
    dock.add("a", "terminal");
    const id = dock.activeId ?? "";
    await useTerminals().start(id, 80, 24);
    terminals.readTerminalJob.mockResolvedValue({ state: "running", name: "vim" });
    const closing = [dock.close(id), dock.close(id)];
    await settle();
    expect(openConfirm.value?.text[0]).toContain("vim (a)");
    openConfirm.value?.answer(false);
    await Promise.all(closing);
    expect(dock.tabs).toHaveLength(1);
    expect(terminals.closeTerminal).not.toHaveBeenCalled();
    const agreed = dock.close(id);
    await settle();
    openConfirm.value?.answer(true);
    await agreed;
    expect(dock.tabs).toEqual([]);
    expect(terminals.closeTerminal).toHaveBeenCalledTimes(1);
  });

  it("keeps its height in the settings and not below the smallest one", () => {
    const dock = useDock();
    expect(useSettings().dockHeight).toBeNull();
    dock.height = 420.4;
    expect(useSettings().dockHeight).toBe(420);
    dock.height = 3;
    expect(dock.height).toBe(minDockHeight);
    dock.toggleMaximized();
    expect(dock.mode).toBe("maximized");
    dock.toggleMaximized();
    expect(dock.mode).toBe("normal");
  });
});
