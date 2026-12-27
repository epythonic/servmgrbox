/** Проверки окна: настройки для macOS не расходятся с общими, полноэкранный режим виден интерфейсу. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import macos from "../../../src-tauri/tauri.macos.conf.json";
import common from "../../../src-tauri/tauri.conf.json";
import { watchFullscreen } from "./window";

const appWindow = vi.hoisted(() => {
  /** Подписчик на перемену размера окна. */
  const resized: { current: (() => void) | null } = { current: null };
  return { isFullscreen: vi.fn<() => Promise<boolean>>(), resized, unlisten: vi.fn<() => void>() };
});
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isFullscreen: appWindow.isFullscreen,
    onResized: (handler: () => void) => {
      appWindow.resized.current = handler;
      return Promise.resolve(appWindow.unlisten);
    },
  }),
}));

/** Поля, которыми окно macOS отличается: рамку там даёт система. */
const frameFields = new Set(["decorations", "titleBarStyle", "hiddenTitle", "trafficLightPosition"]);

/** Настройки окон без полей рамки. */
function withoutFrame(windows: readonly object[]): object[] {
  return windows.map((window) => Object.fromEntries(Object.entries(window).filter(([field]) => !frameFields.has(field))));
}

describe("window settings", () => {
  // Tauri заменяет список окон целиком: поле, забытое в файле для macOS, там не действует.
  it("differ on macOS only in the frame", () => {
    expect(withoutFrame(macos.app.windows)).toEqual(withoutFrame(common.app.windows));
  });

  it("leave the frame to the system on macOS only", () => {
    expect(macos.app.windows.map((window) => window.decorations)).toEqual([true]);
    expect(common.app.windows.map((window) => window.decorations)).toEqual([false]);
  });
});

describe("watchFullscreen", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    appWindow.resized.current = null;
  });

  it("tells the state at the start, on the way there and back", async () => {
    const seen: boolean[] = [];
    appWindow.isFullscreen.mockResolvedValueOnce(false).mockResolvedValueOnce(true).mockResolvedValueOnce(false);
    await watchFullscreen((fullscreen) => { seen.push(fullscreen); });
    appWindow.resized.current?.();
    await vi.waitFor(() => { expect(seen).toEqual([false, true]); });
    appWindow.resized.current?.();
    await vi.waitFor(() => { expect(seen).toEqual([false, true, false]); });
  });

  it("ignores an answer that came after a newer one", async () => {
    const seen: boolean[] = [];
    appWindow.isFullscreen.mockResolvedValueOnce(false);
    await watchFullscreen((fullscreen) => { seen.push(fullscreen); });
    let late: (value: boolean) => void = () => undefined;
    appWindow.isFullscreen.mockReturnValueOnce(new Promise((resolve) => { late = resolve; })).mockResolvedValueOnce(true);
    appWindow.resized.current?.();
    appWindow.resized.current?.();
    await vi.waitFor(() => { expect(seen).toEqual([false, true]); });
    late(false);
    await Promise.resolve();
    expect(seen).toEqual([false, true]);
  });

  it("stops when asked", async () => {
    appWindow.isFullscreen.mockResolvedValue(false);
    const stop = await watchFullscreen(() => undefined);
    stop();
    expect(appWindow.unlisten).toHaveBeenCalledOnce();
  });
});
