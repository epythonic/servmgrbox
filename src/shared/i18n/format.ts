/**
 * Числа, объёмы, длительности и время на языке интерфейса. Числа и даты
 * пишет `Intl`, слова берутся из словаря: длительность `Intl` в WebKit и
 * Chromium пишет по-разному.
 */
import { useI18n } from "vue-i18n";
import { leadingParts, splitBytes, splitDuration } from "../lib/format-values";

/** Форматирование, которое следует за языком интерфейса. */
export interface Formatters {
  /** Число с заданным наибольшим числом знаков после запятой. */
  number: (value: number, digits?: number) => string;
  /** Число ровно с таким числом знаков после запятой: «2,00». */
  fixed: (value: number, digits: number) => string;
  /** Проценты из числа от 0 до 100: «45 %» или «45%»; `digits` — наибольшее число знаков после запятой. */
  percent: (value: number, digits?: number) => string;
  /** Объём в байтах с единицей: «1,5 ГБ» или «1.5 GB». */
  bytes: (value: number) => string;
  /** Длительность словами: «3 дня 4 часа». */
  duration: (seconds: number) => string;
  /** Время суток с секундами из `Date.now()`. */
  time: (timestamp: number) => string;
  /** Дата и время без секунд из `Date.now()`: когда изменён файл. */
  dateTime: (timestamp: number) => string;
  /** Время суток без секунд из `Date.now()`. */
  clock: (timestamp: number) => string;
  /** День из `Date.now()`: «Сегодня», «Вчера» или дата. */
  recentDay: (timestamp: number) => string;
  /** День из строки `ГГГГ-ММ-ДД`: он один и тот же в любом часовом поясе. */
  day: (value: string) => string;
}

/** Перевод по ключу словаря; третий аргумент выбирает форму числа. */
type Translate = (key: string, named?: Record<string, unknown>, plural?: number) => string;

/**
 * Собирает форматирование из перевода и текущего языка. Язык спрашивается при
 * каждом вызове, поэтому результат следует за сменой языка.
 */
export function createFormatters(t: Translate, locale: () => string): Formatters {
  /** Число с разделителями языка и не больше чем `digits` знаками после запятой. */
  const number = (value: number, digits = 0): string => new Intl.NumberFormat(locale(), { maximumFractionDigits: digits }).format(value);
  return {
    number,
    fixed: (value, digits) => new Intl.NumberFormat(locale(), { minimumFractionDigits: digits, maximumFractionDigits: digits }).format(value),
    percent: (value, digits = 0) => new Intl.NumberFormat(locale(), { style: "percent", maximumFractionDigits: digits }).format(value / 100),
    bytes(value) {
      const amount = splitBytes(value);
      return t("units.amount", { value: number(amount.value, amount.digits), unit: t(`units.${amount.unit}`) });
    },
    duration(seconds) {
      const parts = leadingParts(splitDuration(seconds));
      return parts.length ? parts.map(({ unit, count }) => t(`duration.${unit}`, { count: number(count) }, count)).join(" ") : t("duration.lessThanMinute");
    },
    time: (timestamp) => new Intl.DateTimeFormat(locale(), { hour: "2-digit", minute: "2-digit", second: "2-digit" }).format(timestamp),
    dateTime: (timestamp) => new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" }).format(timestamp),
    clock: (timestamp) => new Intl.DateTimeFormat(locale(), { hour: "2-digit", minute: "2-digit" }).format(timestamp),
    recentDay(timestamp) {
      const now = new Date();
      const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
      const day = new Date(timestamp).toDateString();
      if (day === now.toDateString()) return t("day.today");
      return day === yesterday.toDateString() ? t("day.yesterday") : new Intl.DateTimeFormat(locale(), { dateStyle: "long" }).format(timestamp);
    },
    day: (value) => new Intl.DateTimeFormat(locale(), { dateStyle: "long", timeZone: "UTC" }).format(Date.parse(value)),
  };
}

/** Форматирование для компонента; оно меняется вместе с языком интерфейса. */
export function useFormatters(): Formatters {
  const { t, locale } = useI18n();
  return createFormatters((key, named = {}, plural) => (plural === undefined ? t(key, named) : t(key, named, plural)), () => locale.value);
}
