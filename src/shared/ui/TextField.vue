<!-- Подписанное поле ввода с пояснением и ошибкой под ним. Остальные атрибуты достаются самому полю. -->
<script setup lang="ts">
import { computed, useId } from "vue";

defineOptions({ inheritAttrs: false });
const { type = "text", error = "", hint = "" } = defineProps<{
  label: string;
  type?: "text" | "password";
  /** Почему значение не годится; пусто, если ошибки нет. */
  error?: string;
  hint?: string;
}>();
const value = defineModel<string>({ required: true });
const id = useId();
const described = computed(() => [hint ? `${id}-hint` : "", error ? `${id}-error` : ""].filter(Boolean).join(" ") || undefined);
</script>

<template>
  <div class="text-field">
    <label :for="id">{{ label }}</label>
    <input :id="id" v-model="value" autocomplete="off" autocapitalize="off" spellcheck="false" v-bind="$attrs" :type="type" :aria-invalid="error !== ''" :aria-describedby="described" />
    <p v-if="hint" :id="`${id}-hint`" class="hint">{{ hint }}</p>
    <p :id="`${id}-error`" class="error" role="status">{{ error }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .text-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;

    & input {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }

      &:read-only {
        color: var(--muted);
      }
    }
  }

  .hint {
    color: var(--muted);
    font-size: 13px;
  }

  .error {
    color: var(--err);

    &:empty {
      display: none;
    }
  }
}
</style>
