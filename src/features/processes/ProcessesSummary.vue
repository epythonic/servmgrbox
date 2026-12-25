<!-- Главное о процессах над списком: сколько их, чем занят процессор и память. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ProcessList } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import type { ProcessRow } from "./processes";

const { rows, list } = defineProps<{ rows: readonly ProcessRow[]; list: ProcessList }>();
const { t } = useI18n();
const format = useFormatters();

const own = computed(() => rows.filter(({ kernel }) => !kernel).length);
/** Что значит процент в столбце «Процессор». */
const scale = computed(() => (list.cores === null ? t("processes.summary.oneCore") : t("processes.summary.cores", { count: format.number(list.cores), all: format.percent(list.cores * 100) }, list.cores)));
const memory = computed(() => (list.memoryTotalBytes === null ? "" : t("processes.summary.memory", { total: format.bytes(list.memoryTotalBytes) })));
</script>

<template>
  <section class="summary" data-processes="summary">
    <p role="status" data-processes="headline"><strong>{{ t("processes.summary.count", { count: format.number(own) }, own) }}</strong></p>
    <p class="muted" data-processes="scale">{{ scale }}</p>
    <p class="muted" data-processes="memory-note">{{ memory }}</p>
  </section>
</template>

<style scoped>
@layer components {
  .summary {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    gap: 4px 16px;
    padding: 10px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--panel);
    overflow-wrap: anywhere;
  }

  strong {
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
