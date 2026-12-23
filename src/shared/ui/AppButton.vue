<!-- Кнопка с текстом, значком или и тем и другим. Кнопке без текста нужен `label`. -->
<script setup lang="ts">
import AppIcon from "./AppIcon.vue";
import type { IconName } from "./icon-paths";

const { variant = "plain", label = undefined, icon = undefined, pressed = undefined } = defineProps<{
  /** `primary` — главное действие, `quiet` — без рамки, для значков. */
  variant?: "plain" | "primary" | "quiet";
  /** Подпись для кнопки, на которой виден только значок. */
  label?: string;
  icon?: IconName;
  /** Для кнопок-переключателей: включено ли сейчас. */
  pressed?: boolean;
}>();
</script>

<template>
  <button type="button" :class="['app-button', variant, { square: label }]" :aria-label="label" :title="label" :aria-pressed="pressed">
    <AppIcon v-if="icon" :name="icon" :size="16" />
    <slot />
  </button>
</template>

<style scoped>
@layer components {
  .app-button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-height: 30px;
    padding: 0 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    white-space: nowrap;

    &:hover:not(:disabled) {
      background: var(--hover);
    }

    &[aria-pressed="true"] {
      border-color: var(--acc);
      background: var(--sel);
      font-weight: 600;
    }

    &.primary {
      border-color: var(--acc);
      background: var(--acc);
      color: var(--accfg);
      font-weight: 600;

      &:hover:not(:disabled) {
        background: color-mix(in srgb, var(--acc) 88%, var(--text));
      }

      &:focus-visible {
        outline-color: var(--text);
      }
    }

    &.quiet {
      border-color: transparent;
      color: var(--muted);
    }

    &.square {
      width: 30px;
      flex: none;
      padding: 0;
    }
  }
}
</style>
