<!-- Точка состояния подключения. Состояние не только цветом: у точки есть подпись и форма. -->
<script setup lang="ts">
import { useI18n } from "vue-i18n";

defineProps<{ connected: boolean }>();
const { t } = useI18n();
</script>

<template>
  <span :class="['status-dot', { connected }]" role="img" :aria-label="connected ? t('status.connected') : t('status.disconnected')" :title="connected ? t('status.connected') : t('status.disconnected')" />
</template>

<style scoped>
@layer components {
  .status-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border: 2px solid var(--muted);
    border-radius: 50%;

    &.connected {
      border-color: var(--acc);
      background: var(--acc);
    }
  }
}
</style>
