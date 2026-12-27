<!-- Подписанное поле в несколько строк с пояснением и ошибкой под ним. Остальные атрибуты достаются самому полю. -->
<script setup lang="ts">
import { computed, useId } from "vue";

defineOptions({ inheritAttrs: false });
const { error = "", hint = "", rows = 4 } = defineProps<{
  label: string;
  rows?: number;
  /** Почему значение не годится; пусто, если ошибки нет. */
  error?: string;
  hint?: string;
}>();
const value = defineModel<string>({ required: true });
const id = useId();
const described = computed(() => [hint ? `${id}-hint` : "", error ? `${id}-error` : ""].filter(Boolean).join(" ") || undefined);
</script>

<template>
  <div class="text-area-field">
    <label :for="id">{{ label }}</label>
    <textarea :id="id" v-model="value" v-bind="$attrs" :rows="rows" :aria-invalid="error !== ''" :aria-describedby="described" />
    <p v-if="hint" :id="`${id}-hint`" class="hint">{{ hint }}</p>
    <p :id="`${id}-error`" class="error" role="status">{{ error }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .text-area-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  textarea {
    width: 100%;
    padding: 8px 10px;
    border: 1px solid var(--line-strong);
    border-radius: 6px;
    background: var(--bg);
    line-height: 1.5;
    resize: vertical;
  }

  .hint {
    color: var(--muted);
  }

  .error {
    color: var(--err);

    &:empty {
      display: none;
    }
  }
}
</style>
