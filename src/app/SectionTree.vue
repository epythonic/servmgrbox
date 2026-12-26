<!--
  Дерево разделов. Стрелки ходят по видимым строкам, вправо и влево раскрывают
  и закрывают группу, Enter открывает раздел.
-->
<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import ProblemMark from "@/features/problems/ProblemMark.vue";
import { worstOf } from "@/features/problems/rules";
import type { ProblemLevel, ServerCapabilities } from "@/shared/api/models";
import { groupOf, isTool, missingRequirement, navigation, sections, type GroupId, type Requirement, type SectionId, type ToolId } from "@/shared/sections";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { IconName } from "@/shared/ui/icon-paths";
import { missingText } from "./missing";

const { current, expanded, capabilities, opened, marks } = defineProps<{
  current: SectionId;
  /** Раскрытые группы. */
  expanded: readonly string[];
  /** Возможности сервера; `null`, пока они неизвестны. */
  capabilities: ServerCapabilities | null;
  /** Сколько вкладок нижней панели открыто у сервера: терминалов и журналов. */
  opened: Readonly<Record<ToolId, number>>;
  /** Разделы, где есть проблема, и её уровень. */
  marks: ReadonlyMap<SectionId, ProblemLevel>;
}>();
const emit = defineEmits<{ select: [section: SectionId]; toggle: [group: GroupId] }>();
const { t } = useI18n();
const tree = useTemplateRef("tree");

/** Видимая строка дерева. */
type Row =
  | { kind: "section"; id: SectionId; icon: IconName; level: 1 | 2; group: GroupId | null; missing: Requirement | null }
  | { kind: "group"; id: GroupId; icon: IconName; level: 1; open: boolean; missing: Requirement | null; holdsCurrent: boolean };

const rows = computed<Row[]>(() =>
  navigation.flatMap((item): Row[] => {
    if (item.kind === "section") return [{ kind: "section", id: item.id, icon: sections[item.id].icon, level: 1, group: null, missing: missingRequirement(item.id, capabilities) }];
    const reasons = item.children.map((id) => missingRequirement(id, capabilities));
    // Одна причина на всю группу пишется один раз, у группы.
    const [first = null] = reasons;
    const shared = first !== null && reasons.every((reason) => reason === first) ? first : null;
    const open = expanded.includes(item.id);
    const head: Row = { kind: "group", id: item.id, icon: item.icon, level: 1, open, missing: shared, holdsCurrent: groupOf(current) === item.id };
    if (!open) return [head];
    return [head, ...item.children.map((id, index): Row => ({ kind: "section", id, icon: sections[id].icon, level: 2, group: item.id, missing: reasons[index] ?? null }))];
  }),
);

/** Сколько вкладок панели открывает эта строка; ноль — нечего показывать. */
const openedBy = (row: Row): number => (row.kind === "section" && isTool(row.id) ? opened[row.id] : 0);

/** Отметка строки. Раскрытая группа молчит: отметка стоит на её разделе. */
function markOf(row: Row): ProblemLevel | null {
  if (row.kind === "section") return marks.get(row.id) ?? null;
  if (row.open) return null;
  const item = navigation.find((one) => one.kind === "group" && one.id === row.id);
  return item?.kind === "group" ? worstOf(item.children.flatMap((id) => marks.get(id) ?? [])) : null;
}

/** Строка, на которую попадает Tab. */
const focusedId = ref<string>(current);
watch(() => current, (id) => { focusedId.value = id; });
/** Если строка исчезла вместе с группой, фокус достаётся первой. */
const tabStop = computed(() => (rows.value.some((row) => row.id === focusedId.value) ? focusedId.value : rows.value[0]?.id));

/** Ставит фокус на строку. */
async function focusRow(id: string | undefined): Promise<void> {
  if (!id) return;
  focusedId.value = id;
  await nextTick();
  tree.value?.querySelector<HTMLElement>(`[data-row="${id}"]`)?.focus();
}

/** Открывает раздел или раскрывает группу. */
function activate(row: Row): void {
  focusedId.value = row.id;
  if (row.kind === "group") emit("toggle", row.id);
  else if (!row.missing) emit("select", row.id);
}

/** Управление деревом с клавиатуры. */
function onKeydown(event: KeyboardEvent, row: Row): void {
  const index = rows.value.findIndex((item) => item.id === row.id);
  const step = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: rows.value.length - 1 }[event.key];
  if (step !== undefined) void focusRow(rows.value[Math.max(0, step)]?.id);
  else if (event.key === "Enter" || event.key === " ") activate(row);
  else if (event.key === "ArrowRight" && row.kind === "group") {
    if (row.open) void focusRow(rows.value[index + 1]?.id);
    else emit("toggle", row.id);
  } else if (event.key === "ArrowLeft") {
    if (row.kind === "group" && row.open) emit("toggle", row.id);
    else if (row.kind === "section" && row.group) void focusRow(row.group);
  } else return;
  event.preventDefault();
}
</script>

<template>
  <ul ref="tree" class="section-tree" role="tree" :aria-label="t('sidebar.label')">
    <li
      v-for="row in rows"
      :key="row.id"
      role="treeitem"
      :class="['row', { nested: row.level === 2, selected: row.kind === 'section' ? row.id === current : row.holdsCurrent && !row.open }]"
      :data-row="row.id"
      :data-section="row.kind === 'section' ? row.id : undefined"
      :data-group="row.kind === 'group' ? row.id : undefined"
      :aria-level="row.level"
      :aria-expanded="row.kind === 'group' ? row.open : undefined"
      :aria-selected="row.kind === 'section' && row.id === current"
      :aria-disabled="row.kind === 'section' && row.missing !== null"
      :tabindex="row.id === tabStop ? 0 : -1"
      @click="activate(row)"
      @keydown="onKeydown($event, row)"
    >
      <AppIcon :name="row.icon" />
      <span class="text">
        <span class="label">{{ row.kind === "group" ? t(`groups.${row.id}`) : t(`sections.${row.id}`) }}</span>
        <small v-if="row.missing && (row.kind === 'group' || row.level === 1 || !rows.some((item) => item.kind === 'group' && item.id === row.group && item.missing))">{{ missingText(row.missing, capabilities) }}</small>
      </span>
      <ProblemMark v-if="markOf(row)" :level="markOf(row) ?? 'attention'" />
      <span v-if="openedBy(row)" class="count" :aria-label="t('dock.opened', { count: openedBy(row) })" data-shell="opened">{{ openedBy(row) }}</span>
      <AppIcon v-if="row.kind === 'group'" name="chevron" :size="14" :class="['chevron', { open: row.open }]" />
    </li>
  </ul>
</template>

<style scoped>
@layer components {
  .section-tree {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .row {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
    min-height: 34px;
    padding: 4px 8px;
    border-radius: 6px;
    color: var(--muted);
    cursor: pointer;
    user-select: none;

    &:hover {
      background: var(--hover);
    }

    &.nested {
      padding-left: 28px;
    }

    &.selected {
      background: var(--sel);
      color: var(--text);
      font-weight: 600;

      > :deep(.app-icon:first-child) {
        color: var(--acc);
      }
    }

    &[aria-disabled="true"] {
      cursor: not-allowed;

      .label,
      > :deep(.app-icon) {
        opacity: 0.65;
      }
    }
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    line-height: 1.25;
  }

  .label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  small {
    font-size: 13px;
    font-weight: 400;
  }

  .count {
    min-width: 22px;
    padding: 0 6px;
    border-radius: 10px;
    background: var(--raise);
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    line-height: 20px;
    text-align: center;
  }

  .chevron {
    transition: transform 0.12s;

    &.open {
      transform: rotate(90deg);
    }
  }
}
</style>
