<!-- Таблица пакетов: версии, пометки и описание. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import type { PackageRow, PackageTab } from "./packages";

const { tab } = defineProps<{ rows: readonly PackageRow[]; tab: PackageTab; selected: string | null; hasMore: boolean }>();
const emit = defineEmits<{ select: [name: string]; more: [] }>();
const { t } = useI18n();
const table = useTemplateRef<HTMLElement>("table");

/** Возвращает выбранную строку на вид. */
function reveal(): void {
  table.value?.querySelector("tr.selected")?.scrollIntoView({ block: "nearest" });
}
// Сведения о пакете укорачивают таблицу, и не сразу, а когда прочитаны:
// выбранная внизу строка иначе ушла бы из вида.
const resizing = new ResizeObserver(reveal);
onMounted(() => { if (table.value) resizing.observe(table.value); });
onBeforeUnmount(() => { resizing.disconnect(); });

const columns = computed((): RecordColumn[] => [
  { key: "version", label: t("packages.columns.version") },
  // Среди обновлений новая версия важнее описания, а в поиске её нет.
  ...(tab === "repositories" ? [] : [{ key: "upgrade", label: t("packages.columns.upgrade"), ...(tab === "installed" ? { spare: 1 as const } : {}) }]),
  { key: "description", label: t("packages.columns.description"), spare: 2 },
]);
</script>

<template>
  <div ref="table" class="table">
    <RecordTable scope="packages" :name-label="t('packages.columns.package')" :columns="columns" :rows="rows" :key-of="(row) => row.name" :name-of="(row) => row.name" :selected="selected" :has-more="hasMore" @select="emit('select', $event)" @more="emit('more')">
      <template #name="{ row }">
        <span v-if="row.installed?.upgrade?.security" class="badge warn" data-packages="security">{{ t("packages.badge.security") }}</span>
        <span v-if="row.installed?.held" class="badge" data-packages="held">{{ t("packages.badge.held") }}</span>
        <span v-if="row.unfinished" class="badge warn" data-packages="unfinished">{{ t("packages.badge.unfinished") }}</span>
        <span v-if="tab === 'repositories' && row.installed" class="badge" data-packages="installed">{{ t("packages.badge.installed") }}</span>
      </template>
      <template #cell="{ row, column }">
        <span v-if="column === 'version'" class="muted" :title="row.installed?.version">{{ row.installed?.version ?? "—" }}</span>
        <span v-else-if="column === 'upgrade'" :title="row.installed?.upgrade?.version">{{ row.installed?.upgrade?.version ?? "—" }}</span>
        <span v-else class="muted" :title="row.description">{{ row.description || "—" }}</span>
      </template>
    </RecordTable>
  </div>
</template>

<style scoped>
@layer components {
  .table {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .badge {
    flex: none;
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--sel);
    color: var(--text);
    font-size: 12px;

    &.warn {
      background: var(--warn-soft);
      color: var(--warn);
    }
  }

  .muted {
    color: var(--muted);
  }
}
</style>
