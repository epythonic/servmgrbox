<!-- Кнопки окна в Linux и Windows: системной рамки у приложения там нет. На macOS кнопки рисует система. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { closeWindow, minimizeWindow, toggleMaximizeWindow } from "@/shared/api/window";
import AppIcon from "@/shared/ui/AppIcon.vue";

const { t } = useI18n();

const controls = {
  minimize: { icon: "minus", run: minimizeWindow },
  maximize: { icon: "square", run: toggleMaximizeWindow },
  close: { icon: "close", run: closeWindow },
} as const;

/** Порядок кнопок слева направо. */
const order = ["minimize", "maximize", "close"] as const;
</script>

<template>
  <div class="window-controls">
    <button v-for="name in order" :key="name" type="button" :class="name" :data-window="name" :aria-label="t(`window.${name}`)" :title="t(`window.${name}`)" @click="controls[name].run()">
      <AppIcon :name="controls[name].icon" :size="14" />
    </button>
  </div>
</template>

<style scoped>
@layer components {
  .window-controls {
    display: flex;
    flex: none;
    align-items: stretch;

    button {
      display: grid;
      place-items: center;
      width: 42px;
      color: var(--muted);

      &:hover {
        background: var(--hover);
        color: var(--text);
      }

      &.close:hover {
        background: var(--err);
        color: var(--panel);
      }
    }
  }
}
</style>
