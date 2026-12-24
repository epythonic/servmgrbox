/** Локализация каркаса: словари, русские формы числа и смена языка. */
import { createI18n } from "vue-i18n";
import type { Language } from "../api/models";
import { en } from "./en";
import { ru, type Messages } from "./ru";

declare module "vue-i18n" {
  /** Ключи словаря подсказываются в `t()`. */
  export interface DefineLocaleMessage extends Messages {}
}

/** Все словари; палитра ищет разделы на обоих языках. */
export const dictionaries: Record<Language, Messages> = { ru, en };

/** Номер русской формы: 0 — «1 сервер», 1 — «3 сервера», 2 — «5 серверов». */
export function russianPlural(count: number): number {
  const lastTwo = Math.abs(count) % 100;
  const last = lastTwo % 10;
  if (last === 1 && lastTwo !== 11) return 0;
  return last >= 2 && last <= 4 && (lastTwo < 12 || lastTwo > 14) ? 1 : 2;
}

/** Язык операционной системы: русский, если он стоит первым, иначе английский. */
export function systemLanguage(languages: readonly string[] = navigator.languages): Language {
  return languages[0]?.toLowerCase().startsWith("ru") ? "ru" : "en";
}

export const i18n = createI18n({
  legacy: false,
  locale: systemLanguage(),
  fallbackLocale: "en",
  messages: dictionaries,
  pluralRules: { ru: russianPlural },
});

/** Меняет язык каркаса сразу, без перезапуска. */
export function setLanguage(language: Language): void {
  i18n.global.locale.value = language;
  document.documentElement.lang = language;
}
