<!-- Значок из общего набора. Всегда декоративный: подпись даёт кнопка или текст рядом. -->
<script setup lang="ts">
import { iconPaths, type IconName } from "./icon-paths";

const { size = 18 } = defineProps<{ name: IconName; size?: number }>();
</script>

<template>
  <!-- eslint-disable vue/no-v-html -- контуры берутся из постоянных строк icon-paths.ts -->
  <svg class="app-icon" :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" v-html="iconPaths[name]" />
  <!-- eslint-enable vue/no-v-html -->
</template>

<style scoped>
@layer components {
  .app-icon {
    flex: none;
  }
}
</style>
