<!--
  Таблица записей папки: выбор, порядок по столбцам и продолжение списка.
  Щелчок по папке или ссылке на папку открывает её, щелчок по остальному —
  выбирает; двойной щелчок по файлу открывает редактор. Чего сервер не
  сообщил, то показано как «нет данных».
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FolderEntry, FolderSort } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { modeSymbols } from "@/shared/lib/file-mode";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { IconName } from "@/shared/ui/icon-paths";
import { canEdit, isBroken, opensAsFolder, ownerText } from "./entries";

const { entries, selected, sort, descending, hasMore, reading } = defineProps<{
  entries: readonly FolderEntry[];
  /** Пути выбранных записей. */
  selected: ReadonlySet<string>;
  sort: FolderSort;
  descending: boolean;
  /** В папке есть записи за показанными. */
  hasMore: boolean;
  reading: boolean;
}>();
const emit = defineEmits<{
  open: [entry: FolderEntry];
  edit: [entry: FolderEntry];
  toggle: [path: string];
  selectAll: [on: boolean];
  sort: [column: FolderSort];
  more: [];
}>();
const { t } = useI18n();
const format = useFormatters();

const columns: readonly FolderSort[] = ["name", "size", "modified"];
const allSelected = computed(() => entries.length > 0 && entries.every((entry) => selected.has(entry.path)));
const someSelected = computed(() => !allSelected.value && entries.some((entry) => selected.has(entry.path)));

/** Значок записи: папка и ссылка на папку выглядят папкой. */
function iconOf(entry: FolderEntry): IconName {
  return opensAsFolder(entry) ? "folder" : "file";
}

/** Вид записи словами, для чтения с экрана и подсказки. */
function kindOf(entry: FolderEntry): string {
  return isBroken(entry) ? t("files.entry.brokenLink") : t(`files.entry.${entry.kind === "directory" ? "folder" : entry.kind}`);
}

/** Щелчок по имени: папка открывается, остальное выбирается. */
function activate(entry: FolderEntry): void {
  if (opensAsFolder(entry)) emit("open", entry);
  else emit("toggle", entry.path);
}

/** Двойной щелчок по файлу открывает редактор, если файл для него годится. */
function openInEditor(entry: FolderEntry): void {
  if (canEdit(entry)) emit("edit", entry);
}

/** Значение `aria-sort` столбца. */
function ariaSort(column: FolderSort): "ascending" | "descending" | "none" {
  if (sort !== column) return "none";
  return descending ? "descending" : "ascending";
}
</script>

<template>
  <div class="scroll">
    <table class="files" data-files="table">
      <thead>
        <tr>
          <th scope="col" class="check">
            <input type="checkbox" :checked="allSelected" :indeterminate="someSelected" :aria-label="t('files.columns.selectAll')" data-files="select-all" @change="emit('selectAll', !allSelected)" />
          </th>
          <th v-for="column in columns" :key="column" scope="col" :class="column" :aria-sort="ariaSort(column)">
            <button type="button" class="sort" :title="t('files.columns.sortBy', { column: t(`files.columns.${column}`) })" :data-files-sort="column" @click="emit('sort', column)">
              <span>{{ t(`files.columns.${column}`) }}</span>
              <span v-if="sort === column" class="mark" :aria-label="t(descending ? 'files.columns.descending' : 'files.columns.ascending')">{{ descending ? "↓" : "↑" }}</span>
            </button>
          </th>
          <th scope="col">{{ t("files.columns.owner") }}</th>
          <th scope="col">{{ t("files.columns.permissions") }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="entry in entries" :key="entry.path" :class="{ selected: selected.has(entry.path) }" :data-files-entry="entry.name">
          <td class="check">
            <input type="checkbox" :checked="selected.has(entry.path)" :aria-label="t('files.entry.pick', { name: entry.name })" @change="emit('toggle', entry.path)" />
          </td>
          <th scope="row" class="name">
            <button type="button" :class="['open', { folder: opensAsFolder(entry) }]" :title="kindOf(entry)" data-files="name" @click="activate(entry)" @dblclick="openInEditor(entry)">
              <AppIcon :name="iconOf(entry)" :size="16" />
              <span class="text">{{ entry.name }}</span>
              <span v-if="entry.link" :class="['target', { broken: isBroken(entry) }]" data-files="link">→ {{ entry.link.target }}<template v-if="isBroken(entry)"> · {{ t("files.entry.brokenLink") }}</template></span>
            </button>
          </th>
          <td class="number">{{ entry.sizeBytes === null ? "" : format.bytes(entry.sizeBytes) }}</td>
          <td class="number">{{ entry.modifiedAt === null ? t("files.entry.noData") : format.dateTime(entry.modifiedAt * 1000) }}</td>
          <td class="mono" data-files="owner">{{ ownerText(entry) ?? t("files.entry.noData") }}</td>
          <td class="mono" data-files="mode">{{ entry.mode === null ? t("files.entry.noData") : modeSymbols(entry.mode) }}</td>
        </tr>
      </tbody>
    </table>
    <div v-if="hasMore" class="more">
      <AppButton :disabled="reading" data-files="more" @click="emit('more')">{{ t("files.list.more") }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .scroll {
    min-height: 0;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
  }

  .files {
    width: 100%;
    min-width: 720px;
    border-spacing: 0;
    border-collapse: separate;
  }

  th,
  td {
    height: 36px;
    padding: 0 12px;
    border-bottom: 1px solid var(--line);
    font-weight: 400;
    text-align: start;
    white-space: nowrap;
  }

  thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    height: 34px;
    background: var(--panel);
    color: var(--muted);
    font-size: 13px;
  }

  tbody tr:last-child :is(th, td) {
    border-bottom: 0;
  }

  tbody tr:hover :is(th, td) {
    background: var(--hover);
  }

  tbody tr.selected :is(th, td) {
    background: var(--sel);
  }

  .check {
    width: 40px;
  }

  input[type="checkbox"] {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--acc);
    vertical-align: middle;
  }

  .sort {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 26px;
    margin: 0 -6px;
    padding: 0 6px;
    border-radius: 6px;

    &:hover {
      background: var(--hover);
    }
  }

  .mark {
    color: var(--acc);
  }

  .name {
    width: 100%;
    max-width: 0;
    white-space: normal;
  }

  .open {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 30px;
    border-radius: 6px;
    color: var(--muted);

    &.folder {
      color: var(--acc);
      font-weight: 600;
    }
  }

  .text {
    overflow: hidden;
    color: var(--text);
    text-overflow: ellipsis;
    white-space: pre;
  }

  .target {
    flex: none;
    max-width: 50%;
    overflow: hidden;
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
    font-weight: 400;
    text-overflow: ellipsis;
    white-space: pre;

    &.broken {
      color: var(--err);
    }
  }

  .number {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }

  .mono {
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
  }

  .more {
    display: flex;
    justify-content: center;
    padding: 10px;
    border-top: 1px solid var(--line);
  }
}
</style>
