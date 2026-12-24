<!--
  Таблица задач cron. Щелчок по строке выбирает задачу, двойной просит её
  изменить. Задача, которая не запустится, отличается от остальных цветом и
  названной причиной.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { CronJob, CronProgram } from "@/shared/api/models";
import AppIcon from "@/shared/ui/AppIcon.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { cutsAtPercent, originText, runText, summaryText } from "./jobs";

const { program } = defineProps<{
  jobs: readonly CronJob[];
  program: CronProgram;
  selected: string | null;
}>();
const emit = defineEmits<{ select: [id: string]; edit: [id: string] }>();
const { t } = useI18n();

const columns = computed((): RecordColumn[] => [
  { key: "schedule", label: t("cron.columns.schedule") },
  { key: "run", label: t("cron.columns.run") },
  { key: "origin", label: t("cron.columns.origin"), spare: 2 },
  { key: "user", label: t("cron.columns.user"), spare: 3 },
]);
</script>

<template>
  <RecordTable scope="cron" :name-label="t('cron.columns.command')" :columns="columns" :rows="jobs" :key-of="(job) => job.id" :name-of="(job) => job.command" :selected="selected" :has-more="false" @select="emit('select', $event)" @details="emit('edit', $event)">
    <template #name="{ row }">
      <span v-if="cutsAtPercent(row.command, program)" class="cut" role="img" :title="t('cron.explain.percent')" :aria-label="t('cron.explain.percent')" data-cron="percent"><AppIcon name="info" :size="14" /></span>
    </template>
    <template #cell="{ row, column }">
      <template v-if="column === 'schedule'">
        <span v-if="summaryText(row.summary)" class="words">{{ `${summaryText(row.summary)} ` }}</span>
        <code class="raw">{{ row.schedule }}</code>
      </template>
      <span v-else-if="column === 'run'" :class="['run', row.run.kind]" :title="runText(row)">{{ runText(row) }}</span>
      <span v-else-if="column === 'origin'" class="muted" :title="originText(row)">{{ originText(row) }}</span>
      <span v-else class="muted">{{ row.user }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .cut {
    display: inline-flex;
    flex: none;
    color: var(--warn);
  }

  .words {
    margin-inline-end: 8px;
  }

  .raw {
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
  }

  .run {
    &:is(.skipped, .never) {
      color: var(--err);
    }

    &:is(.disabled, .unknown, .otherZone) {
      color: var(--muted);
    }
  }

  .muted {
    color: var(--muted);
  }

  /* В узкой таблице остаётся запись расписания: пересказ виден в форме, а место нужнее команде. */
  @container records-table (width < 780px) {
    .words:not(:only-child) {
      display: none;
    }
  }
}
</style>
