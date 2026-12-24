<!--
  Что значит набранное расписание: словами и ближайшими запусками по часам
  сервера, либо почему его не примут. Место занято всегда, чтобы форма не
  прыгала от каждой буквы.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { CronForecast } from "@/shared/api/models";
import { serverTime, summaryText } from "./jobs";

const { forecast } = defineProps<{
  /** `null`, пока ответа нет или расписание не принято. */
  forecast: CronForecast | null;
  /** Почему расписание не примут, абзацами. */
  problem: readonly string[];
  /** Расписание непонятно, но прежнее: сервер его уже принял. */
  odd: boolean;
  /** Пояс сервера; `null`, если его часы не прочитаны. */
  offset: string | null;
}>();
const { t } = useI18n();
const words = computed(() => forecast && summaryText(forecast.summary));
/** Что сказать вместо времени, когда его нет. */
const instead = computed(() => {
  switch (forecast?.run.kind) {
    case "atStart": return t("cron.form.atStart");
    case "never": return t("cron.form.never");
    case "unknown": return t("cron.form.noClock");
    default: return null;
  }
});
</script>

<template>
  <div :class="['preview', { wrong: problem.length }]" aria-live="polite" data-cron="preview">
    <p v-for="line in problem" :key="line" data-cron="schedule-problem">{{ line }}</p>
    <p v-if="odd" data-cron="schedule-odd">{{ t("cron.form.odd") }}</p>
    <p v-if="words" class="words" data-cron="words">{{ words }}</p>
    <p v-if="instead" :class="{ never: forecast?.run.kind === 'never' }" data-cron="instead">{{ instead }}</p>
    <template v-if="forecast?.runs.length">
      <p class="muted">{{ t("cron.form.next") }}<template v-if="offset"> ({{ offset }})</template></p>
      <ul data-cron="runs"><li v-for="run in forecast.runs" :key="run">{{ serverTime(run) }}</li></ul>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .preview {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-height: 124px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    overflow-wrap: anywhere;

    &.wrong {
      border-color: var(--err);
      color: var(--err);
    }
  }

  .words {
    font-weight: 600;

    &::first-letter {
      text-transform: uppercase;
    }
  }

  .never {
    color: var(--err);
  }

  .muted {
    color: var(--muted);
  }

  ul {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 0;
    list-style: none;
  }
}
</style>
