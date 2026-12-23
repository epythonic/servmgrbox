/** Значки в виде строки разметки: старый код собирает экраны из строк. */
import { iconPaths } from "../shared/ui/icon-paths";

const paths: Record<string, string> = iconPaths;

/** Разметка значка; неизвестное имя даёт значок «информация». */
export function icon(name: string, className = "icon"): string {
  return `<svg class="${className}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${paths[name] ?? iconPaths.info}</svg>`;
}
