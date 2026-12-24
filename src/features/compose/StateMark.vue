<!-- Состояние проекта или службы: точка и слова. Цвет только повторяет слова. -->
<script setup lang="ts">
import type { ProjectState } from "./projects";

defineProps<{
  tone: ProjectState;
  text: string;
}>();
</script>

<template>
  <span :class="['state', tone]" :title="text"><span class="dot" aria-hidden="true" /><span class="text">{{ text }}</span></span>
</template>

<style scoped>
@layer components {
  .state {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    max-width: 100%;
    color: var(--muted);

    &.running {
      color: var(--acc);
    }

    &.partial {
      color: var(--warn);
    }

    &.trouble {
      color: var(--err);
      font-weight: 600;
    }

    &.absent .dot {
      border: 2px solid currentColor;
      background: none;
    }
  }

  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }

  .text {
    overflow: hidden;
    text-overflow: ellipsis;
  }
}
</style>
