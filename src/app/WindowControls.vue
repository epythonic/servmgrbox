<!-- Кнопки окна: системной рамки у приложения нет. На macOS выглядят и стоят как там принято. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { closeWindow, minimizeWindow, platform, toggleMaximizeWindow } from "@/shared/api/window";
import AppIcon from "@/shared/ui/AppIcon.vue";

const { t } = useI18n();

const controls = {
  minimize: { icon: "minus", run: minimizeWindow },
  maximize: { icon: "square", run: toggleMaximizeWindow },
  close: { icon: "close", run: closeWindow },
} as const;

/** Порядок кнопок слева направо. */
const order = platform === "macos" ? (["close", "minimize", "maximize"] as const) : (["minimize", "maximize", "close"] as const);
</script>

<template>
  <div :class="['window-controls', platform]">
    <button v-for="name in order" :key="name" type="button" :class="name" :data-window="name" :aria-label="t(`window.${name}`)" :title="t(`window.${name}`)" @click="controls[name].run()">
      <AppIcon :name="controls[name].icon" :size="platform === 'macos' ? 8 : 14" />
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

    &.macos {
      align-items: center;
      gap: 8px;
      padding: 0 12px;

      button {
        width: 13px;
        height: 13px;
        border-radius: 50%;
        color: transparent;

        &.close {
          background: #ed6a5e;
        }

        &.minimize {
          background: #f4bd4f;
        }

        &.maximize {
          background: #62c554;
        }
      }

      &:hover button {
        color: rgb(0 0 0 / 55%);
      }
    }
  }
}
</style>
