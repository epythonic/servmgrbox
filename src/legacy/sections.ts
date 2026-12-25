/**
 * Соответствие разделов дерева старым экранам.
 * Разделов, которые уже показывает каркас (`src/app/screens.ts`), здесь нет.
 */
import type { SectionId } from "../shared/sections";
import type { View } from "./types";

/** Разделы, которые ещё показывает старый код; старый экран называется так же. */
type LegacySection = Extract<SectionId, View>;

const views = { terminal: true, security: true, logs: true } as const satisfies Record<LegacySection, true>;

/** Показывает ли раздел старый код. */
export function isLegacySection(section: SectionId): section is LegacySection {
  return Object.hasOwn(views, section);
}

/** Старый экран для раздела. Просьба показать раздел каркаса — ошибка в каркасе. */
export function viewOf(section: SectionId): View {
  if (!isLegacySection(section)) throw new Error(`The old interface has no screen for ${section}`);
  return section;
}

/** Раздел для старого экрана: нужен, когда переход сделал сам старый код. */
export function sectionOf(view: View): SectionId {
  return view;
}
