<!--
  Линия из измеренных значений. Неизмеренное место — разрыв, а не прямая
  через него. Рисуется, только когда значений хотя бы два: одна точка графиком
  не является.
-->
<script setup lang="ts">
import { computed } from "vue";
import { measuredCount, sparkPath } from "./spark-path";

const { values, max, slots, label } = defineProps<{
  /** Значения по порядку времени; `null` — измерения не было. */
  values: readonly (number | null)[];
  /** Значение у верхнего края графика. */
  max: number;
  /** На сколько значений рассчитана ширина. */
  slots: number;
  /** Что на графике: читается вслух вместо рисунка. */
  label: string;
}>();

const width = 240;
const height = 36;
const path = computed(() => sparkPath(values, { width, height, max, slots, inset: 2 }));
const drawn = computed(() => measuredCount(values.slice(-slots)) >= 2);
</script>

<template>
  <svg v-if="drawn" class="spark-line" :viewBox="`0 0 ${width} ${height}`" preserveAspectRatio="none" role="img" :aria-label="label">
    <path :d="path" />
  </svg>
</template>

<style scoped>
@layer components {
  .spark-line {
    display: block;
    width: 100%;
    height: 36px;

    path {
      fill: none;
      stroke: var(--acc);
      stroke-width: 1.5;
      stroke-linecap: round;
      stroke-linejoin: round;
      vector-effect: non-scaling-stroke;
    }
  }
}
</style>
