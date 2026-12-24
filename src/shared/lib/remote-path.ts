/**
 * Пути на сервере: части, родитель, соединение и проверка имени. Путь —
 * строка байт в байт: пробел на краю имени остаётся частью имени, а `.` и
 * `..` в пути не появляются — бэкенд такие пути отклоняет.
 */

/** Часть пути для строки «путь по частям». */
export interface PathPart {
  /** Имя папки; у корня — `/`. */
  name: string;
  /** Полный путь до этой части. */
  path: string;
}

/** Убирает косую черту в конце; корень остаётся корнем. */
function trimmed(path: string): string {
  const cut = path.replace(/\/+$/, "");
  return cut === "" ? "/" : cut;
}

/** Части пути от корня до самой папки. */
export function partsOf(path: string): PathPart[] {
  const names = trimmed(path).split("/").filter((name) => name !== "");
  const parts: PathPart[] = [{ name: "/", path: "/" }];
  let current = "";
  for (const name of names) {
    current += `/${name}`;
    parts.push({ name, path: current });
  }
  return parts;
}

/** Папка уровнем выше; у корня — сам корень. */
export function parentOf(path: string): string {
  const cut = trimmed(path);
  const at = cut.lastIndexOf("/");
  return at <= 0 ? "/" : cut.slice(0, at);
}

/** Путь записи с этим именем в папке. */
export function childOf(folder: string, name: string): string {
  return folder === "/" ? `/${name}` : `${trimmed(folder)}/${name}`;
}

/** Имя записи без пути; годится и для локального пути Windows. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter((part) => part !== "").at(-1) ?? path;
}

/**
 * Называет ли имя одну запись своей папки. Те же правила проверяет бэкенд;
 * здесь они нужны, чтобы форма сказала об ошибке сразу.
 */
export function isEntryName(name: string): boolean {
  return name !== "" && name !== "." && name !== ".." && !name.includes("/") && !name.includes("\0");
}
