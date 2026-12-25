<!--
  Одна папка измерения: путь к ней по частям и то, что в ней лежит, от больших к
  меньшим. Щелчок по папке открывает её; файл и папку можно показать в «Файлах».
-->
<script setup lang="ts">
import { computed, ref } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { partsOf } from "@/shared/lib/remote-path";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import MeterBar from "@/shared/ui/MeterBar.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { isExact, pageSize, rowsIn, treeOf, type FolderRow, type Measured } from "./disk";

const { measured, folder } = defineProps<{ measured: Measured; folder: string; busy: boolean }>();
const emit = defineEmits<{ enter: [folder: string]; measure: [folder: string]; openEntry: [path: string, folder: boolean] }>();
const { t } = useI18n();
const format = useFormatters();

const tree = computed(() => treeOf(measured.result));
const rows = computed(() => rowsIn(tree.value, measured.result, folder));
/** Сколько строк показано; у новой папки счёт свой, потому что компонент создаётся заново. */
const limit = ref(pageSize);
/** Части пути от измеренной папки: выше неё ничего не измерено. */
const parts = computed(() => {
  const root = measured.result.folder;
  return partsOf(folder).filter(({ path }) => path.length >= root.length).map((part) => (part.path === root ? { ...part, name: root } : part));
});
const refreshedAt = computed(() => measured.refreshed.get(folder));

const columns = computed((): RecordColumn[] => [
  { key: "size", label: t("disk.tree.size") },
  { key: "share", label: t("disk.tree.share"), spare: 1 },
  { key: "modified", label: t("disk.tree.modified"), spare: 2 },
  { key: "open", label: "" },
]);

/** Имя строки для показа и экранного диктора. */
function titleOf(row: FolderRow): string {
  if (row.kind === "rest") return t("disk.tree.rest");
  return row.kind === "unnamed" ? t("disk.tree.unnamed", { name: row.name }) : row.name;
}

/** Щелчок по папке открывает её; остальное только выбрать нельзя: действие у файла одно, и у него своя кнопка. */
function pick(key: string): void {
  if (rows.value.some((row) => row.key === key && row.kind === "folder")) emit("enter", key);
}
</script>

<template>
  <nav class="path" :aria-label="t('disk.tree.path')" data-disk="path">
    <template v-for="(part, index) in parts" :key="part.path">
      <span v-if="index > (parts[0]?.path === '/' ? 1 : 0)" class="muted">/</span>
      <button type="button" class="part" :aria-current="part.path === folder ? 'location' : undefined" :data-disk-part="part.path" @click="emit('enter', part.path)">{{ part.name }}</button>
    </template>
    <AppButton v-if="folder !== measured.result.folder && isExact(folder)" icon="refresh" :disabled="busy" data-disk="measure-folder" @click="emit('measure', folder)">{{ t("disk.againFolder") }}</AppButton>
  </nav>
  <p v-if="refreshedAt" class="muted" data-disk="refreshed">{{ t("disk.tree.refreshed", { time: format.time(refreshedAt) }) }}</p>
  <p v-if="!rows.length" class="muted" data-disk="empty">{{ t("disk.tree.empty") }}</p>
  <RecordTable v-else scope="disk-entry" :name-label="t('disk.tree.name')" :columns="columns" :rows="rows.slice(0, limit)" :key-of="(row) => row.key" :name-of="titleOf" :selected="null" :has-more="rows.length > limit" @select="pick" @more="limit += pageSize">
    <template #name="{ row }">
      <AppIcon v-if="row.kind === 'folder'" name="chevron" :size="14" />
      <span v-if="row.sparseLength !== null" class="muted">{{ t("disk.tree.sparse", { size: format.bytes(row.sparseLength) }) }}</span>
    </template>
    <template #cell="{ row, column }">
      <span v-if="column === 'size'" :class="{ muted: row.bytes === null }">{{ row.bytes === null ? t("disk.tree.partly") : format.bytes(row.bytes) }}</span>
      <span v-else-if="column === 'share' && row.share !== null" class="share">
        <MeterBar :share="row.share" :label="t('disk.tree.shareOf', { name: titleOf(row) })" />
        <span class="muted">{{ format.percent(row.share * 100) }}</span>
      </span>
      <span v-else-if="column === 'modified' && row.modifiedAt !== null" class="muted">{{ format.dateTime(row.modifiedAt * 1000) }}</span>
      <AppButton v-else-if="column === 'open' && row.path !== null" variant="quiet" icon="files" :label="t('disk.tree.open')" @click.stop="emit('openEntry', row.path, row.kind === 'folder')" />
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .path {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 6px;
  }

  .part {
    min-height: 28px;
    border-radius: 4px;
    color: var(--acc);
    font-family: var(--mono);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
    cursor: pointer;

    &:hover {
      text-decoration: underline;
    }

    &[aria-current] {
      color: inherit;
    }
  }

  .app-button {
    margin-inline-start: 8px;
  }

  .share {
    display: flex;
    align-items: center;
    gap: 10px;

    .meter-bar {
      width: 90px;
    }
  }

  .muted {
    color: var(--muted);
  }
}
</style>
