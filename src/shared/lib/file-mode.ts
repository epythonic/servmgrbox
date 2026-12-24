/**
 * Права файла: число из двенадцати бит в записи `rwxr-xr-x` и в
 * восьмеричной, и обратно из того, что набрал пользователь.
 */

const triads = [
  [0o400, 0o200, 0o100, 0o4000, "s", "S"],
  [0o040, 0o020, 0o010, 0o2000, "s", "S"],
  [0o004, 0o002, 0o001, 0o1000, "t", "T"],
] as const;

/** Права в записи `rwxr-xr-x`; setuid, setgid и sticky показаны как у `ls`. */
export function modeSymbols(mode: number): string {
  let text = "";
  for (const [read, write, execute, special, withExecute, withoutExecute] of triads) {
    text += mode & read ? "r" : "-";
    text += mode & write ? "w" : "-";
    if (mode & special) text += mode & execute ? withExecute : withoutExecute;
    else text += mode & execute ? "x" : "-";
  }
  return text;
}

/** Права в восьмеричной записи: `644`, а с особыми битами — `4755`. */
export function modeOctal(mode: number): string {
  const bits = mode & 0o7777;
  return bits.toString(8).padStart(bits > 0o777 ? 4 : 3, "0");
}

/**
 * Читает права, набранные в восьмеричной записи. Пустая строка — `null`:
 * «не менять». `undefined` — так права не записывают.
 */
export function parseMode(text: string): number | null | undefined {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  if (!/^[0-7]{1,4}$/.test(trimmed)) return undefined;
  return Number.parseInt(trimmed, 8);
}

/**
 * Годится ли строка как владелец или группа: имя или номер. Пустая строка
 * годится и означает «не менять». Те же правила проверяет бэкенд.
 */
export function isOwnerName(text: string): boolean {
  return text === "" || (text.length <= 64 && /^[A-Za-z0-9_][A-Za-z0-9_.-]*\$?$/.test(text));
}
