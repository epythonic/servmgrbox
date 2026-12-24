<!--
  Поле поиска со значком. Свойства и обработчики, заданные снаружи, получает
  само поле ввода. Подпись обязательна: видимого названия у поля нет.
-->
<script setup lang="ts">
import AppIcon from "./AppIcon.vue";

defineOptions({ inheritAttrs: false });
defineProps<{
  /** Подсказка внутри поля и его название для экранного диктора. */
  label: string;
}>();
const query = defineModel<string>({ required: true });
</script>

<template>
  <label class="search">
    <AppIcon name="search" :size="16" />
    <input v-model="query" type="search" :placeholder="label" :aria-label="label" autocomplete="off" autocapitalize="off" spellcheck="false" v-bind="$attrs" />
  </label>
</template>

<style scoped>
@layer components {
  .search {
    display: flex;
    flex: 0 1 260px;
    align-items: center;
    gap: 8px;
    min-width: 0;
    min-height: 30px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
    color: var(--muted);

    &:focus-within {
      outline: 2px solid var(--acc);
      outline-offset: -2px;
    }

    & input {
      flex: 1;
      min-width: 0;
      border: 0;
      outline: 0;
      background: none;
      color: var(--text);
    }
  }
}
</style>
