<!--
  Когда выполнить: сразу, через готовый срок или через своё число минут. Меньше
  десяти минут приложение не назначает и говорит почему.
-->
<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { delays, isDelay, longestDelay, shortestDelay } from "./maintenance";

/** Срок в минутах; `null` — сразу. Неверное число уходит как есть: согласие с ним запрещает окно. */
const minutes = defineModel<number | null>({ required: true });
const { t } = useI18n();

/** Выбранная строка: «сразу», готовый срок или своё число. */
const chosen = ref<"now" | "custom" | number>(minutes.value ?? "now");
/** Набранное число; у пустого поля это пустая строка. */
const typed = ref<number | "">(delays[delays.length - 1] ?? shortestDelay);
const wrong = computed(() => chosen.value === "custom" && !isDelay(Number(typed.value)));

watch([chosen, typed], () => {
  if (chosen.value === "now") minutes.value = null;
  else minutes.value = chosen.value === "custom" ? Number(typed.value) : chosen.value;
});
</script>

<template>
  <fieldset data-maintenance="delay">
    <legend>{{ t("maintenance.power.ask.when") }}</legend>
    <label class="choice"><input v-model="chosen" type="radio" name="power-delay" value="now" data-maintenance="delay-now" />{{ t("maintenance.power.ask.now") }}</label>
    <label v-for="delay in delays" :key="delay" class="choice"><input v-model="chosen" type="radio" name="power-delay" :value="delay" :data-maintenance="`delay-${delay}`" />{{ t("maintenance.power.ask.later", { count: delay }, delay) }}</label>
    <label class="choice"><input v-model="chosen" type="radio" name="power-delay" value="custom" data-maintenance="delay-custom" />{{ t("maintenance.power.ask.custom") }}</label>
    <label v-if="chosen === 'custom'" class="custom">
      <span>{{ t("maintenance.power.ask.minutes", { min: shortestDelay, max: longestDelay }) }}</span>
      <input v-model="typed" type="number" :min="shortestDelay" :max="longestDelay" step="1" :aria-invalid="wrong" data-maintenance="delay-minutes" />
    </label>
    <p class="muted">{{ t("maintenance.power.ask.shortest") }}</p>
  </fieldset>
</template>

<style scoped>
@layer components {
  fieldset {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    border: 0;

    & legend {
      margin-block-end: 6px;
      padding: 0;
      font-weight: 600;
    }
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .custom {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-inline-start: 24px;

    & input {
      width: 100px;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }
  }

  .muted {
    color: var(--muted);
  }
}
</style>
