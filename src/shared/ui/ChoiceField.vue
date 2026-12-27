<!-- Подписанный выбор из списка с пояснением или предупреждением под ним. -->
<script setup lang="ts">
import { useId } from "vue";

defineOptions({ inheritAttrs: false });
const { error = "" } = defineProps<{ label: string; error?: string }>();
const value = defineModel<string>({ required: true });
const id = useId();
</script>

<template>
  <div class="choice-field">
    <label :for="id">{{ label }}</label>
    <select :id="id" v-model="value" v-bind="$attrs" :aria-invalid="error !== ''" :aria-describedby="`${id}-note`"><slot /></select>
    <div :id="`${id}-note`" class="note" role="status">
      <p v-if="error" class="error">{{ error }}</p>
      <slot name="note" />
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .choice-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;

    & select {
      width: 100%;
      min-height: 32px;
      padding: 4px 8px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }
  }

  .note {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: var(--muted);
    font-size: 13px;
    overflow-wrap: anywhere;

    &:not(:has(*)) {
      display: none;
    }
  }

  .error {
    color: var(--err);
    font-size: 14px;
  }
}
</style>
