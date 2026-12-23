/**
 * Величины для показа: объём, доля, длительность. Здесь только расчёт; слова
 * и запись чисел по правилам языка добавляет `shared/i18n/format.ts`.
 */

/** Единица объёма; её название берётся из словаря. */
export type ByteUnit = "B" | "KB" | "MB" | "GB" | "TB";

const byteUnits: readonly ByteUnit[] = ["B", "KB", "MB", "GB", "TB"];

/** Объём, разложенный на число и единицу. */
export interface ByteAmount {
  value: number;
  unit: ByteUnit;
  /** Сколько знаков после запятой показать, чтобы значащих цифр было до трёх. */
  digits: number;
}

/** Раскладывает байты на число и единицу, кратную 1024: `1536` — это 1,5 КБ. */
export function splitBytes(bytes: number): ByteAmount {
  let value = Math.max(0, bytes);
  let index = 0;
  while (value >= 1024 && index < byteUnits.length - 1) {
    value /= 1024;
    index += 1;
  }
  // Показанное число округлено до целого: 1023,9 МБ читались бы как «1024 МБ».
  if (Math.round(value) >= 1024 && index < byteUnits.length - 1) {
    value = 1;
    index += 1;
  }
  const digits = index === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return { value, unit: byteUnits[index] ?? "B", digits };
}

/** Длительность, разложенная на дни, часы и минуты. */
export interface DurationParts {
  days: number;
  hours: number;
  minutes: number;
}

/** Раскладывает секунды на дни, часы и минуты; неполная минута отбрасывается. */
export function splitDuration(seconds: number): DurationParts {
  const total = Math.max(0, Math.floor(seconds / 60));
  return { days: Math.floor(total / 1440), hours: Math.floor(total / 60) % 24, minutes: total % 60 };
}

/**
 * Две старшие ненулевые части длительности: «3 дня 4 часа», «5 часов 12
 * минут», «7 минут». Пустой список — меньше минуты.
 */
export function leadingParts(parts: DurationParts): { unit: keyof DurationParts; count: number }[] {
  const all = [
    { unit: "days", count: parts.days },
    { unit: "hours", count: parts.hours },
    { unit: "minutes", count: parts.minutes },
  ] satisfies { unit: keyof DurationParts; count: number }[];
  const first = all.findIndex((part) => part.count > 0);
  return first < 0 ? [] : all.slice(first, first + 2).filter((part) => part.count > 0);
}

/** Доля от 0 до 1; значение вне пределов прижимается к краю, а не число — к нулю. */
export function clampShare(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
}
