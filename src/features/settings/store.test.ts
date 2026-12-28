/** Проверки настроек вида: перенос из прежней версии, применение и сохранение. */
import { createPinia, setActivePinia } from "pinia";
import { nextTick } from "vue";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AppSettings } from "@/shared/api/models";
import { saveFailure } from "@/shared/lib/save-failure";
import { useSettings } from "./store";

const backend = vi.hoisted(() => ({ getSettings: vi.fn(), saveSettings: vi.fn() }));
vi.mock("@/shared/api/backend", () => backend);
const appWindow = vi.hoisted(() => ({ setZoom: vi.fn(() => Promise.resolve()) }));
vi.mock("@/shared/api/window", () => appWindow);

const nothing: AppSettings = { language: null, theme: null, scale: null, sidebarCollapsed: null, expandedGroups: null, dockHeight: null, vaultLockMinutes: null, watchWhileHidden: null };

/** Подставная тема системы: `change` сообщает о переключении. */
const systemTheme: { matches: boolean; change: (dark: boolean) => void } = { matches: false, change: () => undefined };

describe("settings", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    saveFailure.value = null;
    backend.saveSettings.mockResolvedValue(undefined);
    vi.stubGlobal("matchMedia", () => ({
      matches: systemTheme.matches,
      addEventListener: (_name: string, listener: (event: { matches: boolean }) => void) => {
        systemTheme.change = (dark) => { listener({ matches: dark }); };
      },
    }));
    setActivePinia(createPinia());
  });

  it("takes the theme and the scale from the previous version once", async () => {
    localStorage.setItem("servmgrbox-theme", "dark");
    localStorage.setItem("servmgrbox-interface-scale", "1.2");
    backend.getSettings.mockResolvedValue(nothing);
    const settings = useSettings();
    await settings.load();
    await nextTick();
    expect([settings.theme, settings.scale]).toEqual(["dark", 120]);
    expect(backend.saveSettings).toHaveBeenCalledWith(expect.objectContaining({ theme: "dark", scale: 120 }));
    expect(appWindow.setZoom).toHaveBeenLastCalledWith(120);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(localStorage.length).toBe(0);
  });

  it("keeps the old values when the database refuses them", async () => {
    localStorage.setItem("servmgrbox-theme", "dark");
    backend.getSettings.mockResolvedValue(nothing);
    backend.saveSettings.mockRejectedValue({ message: "disk is full" });
    await useSettings().load();
    expect(localStorage.getItem("servmgrbox-theme")).toBe("dark");
    expect(saveFailure.value).toBe("disk is full");
  });

  it("prefers what the database already has", async () => {
    localStorage.setItem("servmgrbox-theme", "dark");
    backend.getSettings.mockResolvedValue({ ...nothing, theme: "light", scale: 140 });
    const settings = useSettings();
    await settings.load();
    expect([settings.theme, settings.scale]).toEqual(["light", 140]);
  });

  it("follows the system theme only when asked to", async () => {
    backend.getSettings.mockResolvedValue({ ...nothing, theme: "system" });
    const settings = useSettings();
    await settings.load();
    systemTheme.change(true);
    await nextTick();
    expect(document.documentElement.dataset.theme).toBe("dark");
    settings.theme = "light";
    await nextTick();
    expect(document.documentElement.dataset.theme).toBe("light");
    systemTheme.change(false);
  });

  it("steps through the scales and stops at the ends", async () => {
    backend.getSettings.mockResolvedValue({ ...nothing, scale: 180 });
    const settings = useSettings();
    await settings.load();
    settings.stepScale(1);
    settings.stepScale(1);
    expect(settings.scale).toBe(200);
    settings.resetScale();
    settings.stepScale(-1);
    settings.stepScale(-1);
    expect(settings.scale).toBe(80);
  });

  it("saves changes made later", async () => {
    backend.getSettings.mockResolvedValue({ ...nothing, language: "en" });
    const settings = useSettings();
    await settings.load();
    settings.language = "ru";
    settings.toggleGroup("access");
    await nextTick();
    expect(backend.saveSettings).toHaveBeenLastCalledWith(expect.objectContaining({ language: "ru", expandedGroups: ["system", "access"] }));
    expect(document.documentElement.lang).toBe("ru");
  });
});
