<!--
  Карточка одного показателя: название, значение, график или шкала и пояснения.
  Значения нет — так и сказано: ноль на его месте был бы неправдой.
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";

defineProps<{
  title: string;
  /** Значение с единицей; `null` — сервер его не сообщил. */
  value: string | null;
}>();
const { t } = useI18n();
</script>

<template>
  <section class="metric-card">
    <h2>{{ title }}</h2>
    <p :class="['value', { empty: value === null }]" data-overview="value">{{ value ?? t("overview.noData") }}</p>
    <div class="chart"><slot name="chart" /></div>
    <div class="notes"><slot /></div>
  </section>
</template>

<style scoped>
@layer components {
  .metric-card {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    padding: 16px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }

  h2 {
    color: var(--muted);
    font-size: 13px;
    font-weight: 500;
  }

  .value {
    font-size: 26px;
    font-weight: 600;
    line-height: 1.2;
    font-variant-numeric: tabular-nums;

    &.empty {
      color: var(--muted);
      font-size: 16px;
      font-weight: 400;
      line-height: 31px;
    }
  }

  /* Место под график занято всегда: карточка не прыгает, когда он появляется. */
  .chart {
    display: flex;
    flex-direction: column;
    justify-content: center;
    height: 36px;
  }

  .notes {
    display: flex;
    flex-direction: column;
    gap: 2px;
    color: var(--muted);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
}
</style>
