/** Настройки: язык, тема, масштаб, меню, высота нижней панели, срок до запирания паролей и проверка серверов при невидимом окне. Применяет их к окну и сохраняет. */
import { defineStore } from "pinia";
import { computed, ref, watch } from "vue";
import { getSettings, saveSettings } from "@/shared/api/backend";
import type { AppSettings, Language, Theme } from "@/shared/api/models";
import { setZoom } from "@/shared/api/window";
import { setLanguage, systemLanguage } from "@/shared/i18n";
import { createLatestSaver } from "@/shared/lib/latest-saver";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import type { GroupId } from "@/shared/sections";

/** Масштабы, между которыми переключаются кнопки и клавиши, в процентах. */
export const scaleLevels = [80, 100, 120, 140, 160, 180, 200] as const;
const defaultScale = 100;

/** Ключи, под которыми прежние версии хранили вид в WebView. */
const oldThemeKey = "servmgrbox-theme";
const oldScaleKey = "servmgrbox-interface-scale";

/** Тема и масштаб прежней версии; `null` для того, чего там не выбирали. */
export function readOldAppearance(storage: Storage): Pick<AppSettings, "theme" | "scale"> {
  const theme = storage.getItem(oldThemeKey);
  const scale = Math.round(Number(storage.getItem(oldScaleKey)) * 100);
  return {
    theme: theme === "dark" || theme === "light" ? theme : null,
    scale: scaleLevels.find((level) => level === scale) ?? null,
  };
}

export const useSettings = defineStore("settings", () => {
  const language = ref<Language | null>(null);
  const theme = ref<Theme>("system");
  const scale = ref<number>(defaultScale);
  const sidebarCollapsed = ref(false);
  const expandedGroups = ref<string[]>(["system"]);
  /** Высота нижней панели; `null` — её не меняли. */
  const dockHeight = ref<number | null>(null);
  /** Срок простоя до запирания паролей, минут; `null` — не выбирали. Соблюдает его бэкенд. */
  const vaultLockMinutes = ref<number | null>(null);
  /** Проверять ли серверы, когда окна не видно; `null` — не выбирали, и они проверяются. */
  const watchWhileHidden = ref<boolean | null>(null);

  const systemDark = window.matchMedia("(prefers-color-scheme: dark)");
  const systemIsDark = ref(systemDark.matches);
  systemDark.addEventListener("change", (event) => { systemIsDark.value = event.matches; });

  /** Тёмная ли тема сейчас с учётом темы системы. */
  const dark = computed(() => (theme.value === "system" ? systemIsDark.value : theme.value === "dark"));

  watch(dark, (value) => { document.documentElement.dataset.theme = value ? "dark" : "light"; }, { immediate: true });
  watch(language, (value) => { setLanguage(value ?? systemLanguage()); }, { immediate: true });
  watch(scale, (value) => { void setZoom(value).catch(() => undefined); });

  /** Всё, что сохраняется в базе. */
  const saved = computed<AppSettings>(() => ({
    language: language.value,
    theme: theme.value,
    scale: scale.value,
    sidebarCollapsed: sidebarCollapsed.value,
    expandedGroups: [...expandedGroups.value],
    dockHeight: dockHeight.value,
    vaultLockMinutes: vaultLockMinutes.value,
    watchWhileHidden: watchWhileHidden.value,
  }));

  /**
   * Читает настройки и начинает следить за ними. Если в базе вида ещё нет,
   * берёт его из прежней версии и стирает там после удачной записи.
   */
  async function load(): Promise<void> {
    const stored = await getSettings();
    const old = stored.theme === null && stored.scale === null ? readOldAppearance(localStorage) : null;
    language.value = stored.language;
    theme.value = stored.theme ?? old?.theme ?? theme.value;
    scale.value = stored.scale ?? old?.scale ?? scale.value;
    sidebarCollapsed.value = stored.sidebarCollapsed ?? sidebarCollapsed.value;
    expandedGroups.value = stored.expandedGroups ?? expandedGroups.value;
    dockHeight.value = stored.dockHeight;
    vaultLockMinutes.value = stored.vaultLockMinutes;
    watchWhileHidden.value = stored.watchWhileHidden;
    if (old) {
      await saveSettings(saved.value).then(() => {
        localStorage.removeItem(oldThemeKey);
        localStorage.removeItem(oldScaleKey);
      }, reportSaveFailure);
    }
    watch(saved, createLatestSaver(saveSettings, reportSaveFailure));
  }

  /** Меняет масштаб на соседний: `1` — крупнее, `-1` — мельче. */
  function stepScale(direction: 1 | -1): void {
    const index = scaleLevels.findIndex((level) => level === scale.value);
    const next = scaleLevels[(index < 0 ? scaleLevels.indexOf(defaultScale) : index) + direction];
    if (next !== undefined) scale.value = next;
  }

  /** Возвращает обычный масштаб. */
  function resetScale(): void {
    scale.value = defaultScale;
  }

  /** Раскрывает или закрывает группу в дереве; `open` задаёт состояние явно. */
  function toggleGroup(group: GroupId, open = !expandedGroups.value.includes(group)): void {
    if (open === expandedGroups.value.includes(group)) return;
    expandedGroups.value = open ? [...expandedGroups.value, group] : expandedGroups.value.filter((id) => id !== group);
  }

  return { language, theme, scale, sidebarCollapsed, expandedGroups, dockHeight, vaultLockMinutes, watchWhileHidden, dark, load, stepScale, resetScale, toggleGroup };
});
