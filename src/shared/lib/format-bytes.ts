/** Объём данных для показа: сколько передано и сколько всего. */

const units = ["B", "KB", "MB", "GB", "TB"] as const;

/** Байты в виде `512 B`, `1.5 MB`, `12 GB`: до трёх значащих цифр, кратно 1024. */
export function formatBytes(bytes: number): string {
  let value = Math.max(0, bytes);
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${Number(value.toFixed(digits))} ${units[unit] ?? "B"}`;
}
