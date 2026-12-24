<!-- Шкала доли: сколько занято из целого. Тон дублируется текстом рядом, один цвет состояние не сообщает. -->
<script setup lang="ts">
import { computed } from "vue";
import { clampShare } from "../lib/format-values";

const { share, tone = "normal", label } = defineProps<{
  /** Доля от 0 до 1; больше единицы показывается полной шкалой. */
  share: number;
  /** `warn` — требует внимания. */
  tone?: "normal" | "warn";
  /** Что измеряет шкала. */
  label: string;
}>();

const percent = computed(() => Math.round(clampShare(share) * 100));
</script>

<template>
  <div :class="['meter-bar', tone]" role="meter" :aria-label="label" aria-valuemin="0" aria-valuemax="100" :aria-valuenow="percent">
    <span :style="{ inlineSize: `${percent}%` }" />
  </div>
</template>

<style scoped>
@layer components {
  .meter-bar {
    height: 6px;
    overflow: hidden;
    border-radius: 3px;
    background: var(--raise);

    span {
      display: block;
      height: 100%;
      border-radius: 3px;
      background: var(--acc);
    }

    &.warn span {
      background: var(--warn);
    }
  }
}
</style>
