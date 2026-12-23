<!-- Нижняя строка: текущая операция, её сервер и время. Очередь появится вместе с моделью операций. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { legacy, useLegacy } from "@/legacy/bridge";
import { formatElapsed } from "@/shared/lib/format-duration";

const { t } = useI18n();
const operation = computed(() => legacy.value.operation);
const server = computed(() => legacy.value.servers.find((item) => item.id === operation.value?.serverId)?.name);
const now = ref(Date.now());
let timer: number | undefined;

// Часы идут только во время операции.
watch(() => operation.value?.id, (id) => {
  window.clearInterval(timer);
  now.value = Date.now();
  if (id) timer = window.setInterval(() => { now.value = Date.now(); }, 1000);
}, { immediate: true });
onBeforeUnmount(() => { window.clearInterval(timer); });

const elapsed = computed(() => (operation.value ? formatElapsed((now.value - operation.value.startedAt) / 1000) : ""));
</script>

<template>
  <footer class="operation-bar" :aria-label="t('operations.label')">
    <template v-if="operation">
      <span class="spinner" aria-hidden="true" />
      <span class="name" role="status">{{ t(`operations.names.${operation.command}`) }}<template v-if="server"> · {{ server }}</template></span>
      <span class="elapsed">{{ elapsed }}</span>
      <button type="button" class="cancel" data-shell="cancel-operation" @click="useLegacy().cancelOperation()">{{ t("operations.cancel") }}</button>
    </template>
    <span v-else class="idle">{{ t("operations.idle") }}</span>
  </footer>
</template>

<style scoped>
@layer components {
  .operation-bar {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
    height: var(--operation-bar-height);
    padding: 0 14px;
    border-top: 1px solid var(--line);
    background: var(--panel);
    font-size: 13px;
  }

  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--line-strong);
    border-top-color: var(--acc);
    border-radius: 50%;
    animation: turn 0.9s linear infinite;
  }

  .name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .elapsed {
    color: var(--muted);
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
  }

  .cancel {
    height: 22px;
    padding: 0 8px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;

    &:hover {
      background: var(--hover);
    }
  }

  .idle {
    color: var(--muted);
  }
}

@keyframes turn {
  to {
    transform: rotate(360deg);
  }
}
</style>
