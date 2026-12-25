<!--
  Поле формы: подпись, ввод, подсказка и ошибка под ним. Место под ошибку есть
  всегда: появившись, она не сдвигает кнопки под курсором. Свойства, заданные
  снаружи, получает само поле ввода.
-->
<script setup lang="ts">
import { useId, useTemplateRef } from "vue";

defineOptions({ inheritAttrs: false });
defineProps<{
  label: string;
  hint?: string;
  /** Почему введённое не годится; пусто, пока ошибки нет. */
  error?: string;
  type?: "text" | "password";
  /** Значения, которые предлагает поле; ввести можно и другое. */
  options?: readonly string[];
}>();
const value = defineModel<string>({ required: true });
const id = useId();
const input = useTemplateRef("input");
defineExpose({ focus: () => { input.value?.focus(); } });
</script>

<template>
  <div class="field">
    <label :for="id">{{ label }}</label>
    <input :id="id" ref="input" v-model="value" :type="type ?? 'text'" :list="options ? `${id}-options` : undefined" :aria-invalid="Boolean(error)" :aria-describedby="`${id}-hint ${id}-error`" autocapitalize="off" spellcheck="false" autocomplete="off" v-bind="$attrs" />
    <datalist v-if="options" :id="`${id}-options`"><option v-for="option in options" :key="option" :value="option" /></datalist>
    <p v-if="hint" :id="`${id}-hint`" class="hint">{{ hint }}</p>
    <p :id="`${id}-error`" class="error" role="status" data-users="field-error">{{ error }}</p>
  </div>
</template>

<style scoped>
@layer components {
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  input {
    width: 100%;
    min-height: 32px;
    padding: 6px 10px;
    border: 1px solid var(--line-strong);
    border-radius: 6px;
    background: var(--bg);

    &[aria-invalid="true"] {
      border-color: var(--err);
    }
  }

  .hint {
    color: var(--muted);
  }

  .error {
    min-height: 1.5em;
    color: var(--err);
    overflow-wrap: anywhere;
  }
}
</style>
