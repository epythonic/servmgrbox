<!-- Проекты таблицей: состояние словами, сколько служб работает и папка. Щелчок открывает проект. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable from "@/shared/ui/RecordTable.vue";
import { countServices, projectState, type ProjectRow } from "./projects";
import StateMark from "./StateMark.vue";

defineProps<{ rows: readonly ProjectRow[] }>();
const emit = defineEmits<{ open: [key: string] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed(() => [
  { key: "state", label: t("compose.columns.state") },
  { key: "services", label: t("compose.columns.services"), spare: 1 },
  { key: "directory", label: t("compose.columns.directory"), spare: 2 },
] as const);

/** Сколько служб работает; у незапущенного проекта сказать нечего. */
function servicesText(row: ProjectRow): string {
  const { alive, total } = countServices(row);
  return total ? t("compose.working", { alive: format.number(alive), total: format.number(total) }) : "";
}
</script>

<template>
  <RecordTable scope="compose" :name-label="t('compose.columns.name')" :columns="columns" :rows="rows" :key-of="(row) => row.key" :name-of="(row) => row.name" :selected="null" :has-more="false" @select="emit('open', $event)">
    <template #cell="{ row, column }">
      <StateMark v-if="column === 'state'" :tone="projectState(row)" :text="t(`compose.state.${projectState(row)}`)" />
      <span v-else-if="column === 'services'" class="muted number">{{ servicesText(row) }}</span>
      <span v-else class="muted" :title="row.directory ?? undefined">{{ row.directory ?? t("compose.unknownDirectory") }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .number {
    font-variant-numeric: tabular-nums;
  }
}
</style>
