<!--
  Средняя нагрузка за 1, 5 и 15 минут и время работы. Шкала показывает нагрузку
  относительно числа ядер; если оно неизвестно, шкалы нет: сравнивать не с чем.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import MeterBar from "@/shared/ui/MeterBar.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { loadShare } from "./metrics";

const { loadAverages, cores, uptimeSeconds } = defineProps<{
  /** Средняя нагрузка за 1, 5 и 15 минут; `null` — сервер её не сообщил. */
  loadAverages: readonly [number, number, number] | null;
  cores: number | null;
  uptimeSeconds: number | null;
}>();
const { t } = useI18n();
const format = useFormatters();

const windows = [1, 5, 15] as const;
const rows = computed(() => (loadAverages ?? []).map((load, index) => {
  const minutes = windows[index] ?? 1;
  const share = loadShare(load, cores);
  return { minutes, load, share };
}));
</script>

<template>
  <PanelBox :title="t('overview.load.panel')" data-overview="load">
    <ul v-if="rows.length" class="rows">
      <li v-for="row in rows" :key="row.minutes" :data-overview-load="row.minutes">
        <span class="label">{{ t("overview.load.minutes", { count: row.minutes }, row.minutes) }}</span>
        <strong>{{ format.fixed(row.load, 2) }}</strong>
        <template v-if="row.share !== null">
          <MeterBar :share="row.share" :tone="row.share > 1 ? 'warn' : 'normal'" :label="t('overview.load.meter', { count: row.minutes }, row.minutes)" />
          <span class="share">{{ t("overview.load.ofCores", { share: format.percent(row.share * 100) }) }}</span>
        </template>
      </li>
    </ul>
    <p v-else class="empty">{{ t("overview.noData") }}</p>
    <p class="uptime">
      <span>{{ t("overview.load.uptime") }}</span>
      <strong :class="{ empty: uptimeSeconds === null }" data-overview="uptime">{{ uptimeSeconds === null ? t("overview.noData") : format.duration(uptimeSeconds) }}</strong>
    </p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .rows {
    display: grid;
    gap: 10px;

    li {
      display: grid;
      grid-template-columns: 1fr auto;
      align-items: baseline;
      gap: 4px 12px;
    }

    strong {
      font-variant-numeric: tabular-nums;
    }

    .meter-bar,
    .share {
      grid-column: 1 / -1;
    }
  }

  .label,
  .share,
  .empty,
  .uptime span {
    color: var(--muted);
  }

  .share {
    font-size: 13px;
  }

  .uptime {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 4px 12px;
    padding-top: 10px;
    border-top: 1px solid var(--line);

    strong {
      font-weight: 500;

      &.empty {
        color: var(--muted);
        font-weight: 400;
      }
    }
  }
}
</style>
