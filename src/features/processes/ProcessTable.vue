<!-- Таблица процессов: имя с началом команды, номер, пользователь, нагрузка, память и время работы. -->
<script setup lang="ts">
import { computed, onMounted, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { ProcessList } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { ageOf, userOf, type ProcessRow } from "./processes";

const { selected } = defineProps<{ rows: readonly ProcessRow[]; list: ProcessList; selected: string | null; hasMore: boolean }>();
const emit = defineEmits<{ select: [key: string]; more: [] }>();
const { t } = useI18n();
const format = useFormatters();
const table = useTemplateRef<HTMLElement>("table");

/** Возвращает выбранную строку на вид. */
function reveal(): void {
  table.value?.querySelector("tr.selected")?.scrollIntoView({ block: "nearest" });
}
// Сведения укорачивают таблицу, и выбранная внизу строка ушла бы из вида. Только
// при выборе: иначе список прыгал бы за процессом при каждом обновлении.
watch(() => selected, reveal, { flush: "post" });
onMounted(reveal);

const columns = computed((): RecordColumn[] => [
  { key: "cpu", label: t("processes.columns.cpu") },
  { key: "memory", label: t("processes.columns.memory") },
  { key: "pid", label: t("processes.columns.pid"), spare: 1 },
  { key: "user", label: t("processes.columns.user"), spare: 2 },
  { key: "age", label: t("processes.columns.age"), spare: 3 },
]);
</script>

<template>
  <div ref="table" class="table">
    <RecordTable scope="processes" :name-label="t('processes.columns.name')" :columns="columns" :rows="rows" :key-of="(row) => row.key" :name-of="(row) => row.name" :selected="selected" :has-more="hasMore" @select="emit('select', $event)" @more="emit('more')">
      <template #name="{ row }">
        <span v-if="row.command" class="command" :title="row.command">{{ row.command }}</span>
        <span v-else-if="row.kernel" class="command">{{ t("processes.kernelThread") }}</span>
        <span v-else-if="row.state === 'zombie'" class="command">{{ t("processes.states.zombie") }}</span>
      </template>
      <template #cell="{ row, column }">
        <template v-if="column === 'cpu'">
          <span v-if="row.cpu === null" class="muted">{{ t("processes.unknown") }}</span>
          <span v-else :class="{ muted: row.cpu < 0.05 }">{{ format.percent(row.cpu, 1) }}</span>
        </template>
        <span v-else-if="column === 'memory'" :class="{ muted: row.memoryBytes === null }">{{ row.memoryBytes === null ? t("processes.unknown") : format.bytes(row.memoryBytes) }}</span>
        <span v-else-if="column === 'pid'" class="muted">{{ row.pid }}</span>
        <span v-else-if="column === 'user'">{{ userOf(row) }}</span>
        <span v-else class="muted">{{ format.duration(ageOf(row, list)) }}</span>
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

  /* Команда уступает место имени: одинаковые процессы различает она, а главное — имя. */
  .command {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    color: var(--muted);
    font-family: var(--mono);
    font-size: 12px;
    text-overflow: ellipsis;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
