<!--
  Нижняя строка: главная операция, сколько их идёт и сколько ждёт, отметка об
  итогах, которых пользователь ещё не видел, кнопка списка всех операций, список
  терминалов и журналов на других серверах и кнопка нижней панели со счётчиком её
  вкладок.
-->
<script setup lang="ts">
import { computed, nextTick, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { operations } from "@/shared/api/operations";
import { formatElapsed } from "@/shared/lib/format-duration";
import OperationList from "./OperationList.vue";
import { useDock } from "./dock";
import ElsewhereMenu from "./ElsewhereMenu.vue";
import { useClock, useOperationSummary, useOperationTexts } from "./operations";
import { questionOpen } from "@/shared/lib/questions";

const { t } = useI18n();
const { titleOf, serverName, cancel } = useOperationTexts();
const { main, running, queued, attention } = useOperationSummary();
const dock = useDock();
const now = useClock(() => main.value !== null);
const toggle = useTemplateRef("toggle");

/** Список операций открыт. */
const listOpen = ref(false);

const server = computed(() => serverName(main.value?.serverId));
/** Сколько прошло с начала; у ожидающей операции отсчёта нет. */
const elapsed = computed(() => (main.value?.startedAt ? formatElapsed((now.value - main.value.startedAt) / 1000) : ""));
/** Доля переданного в процентах; `null`, пока объём неизвестен. */
const percent = computed(() => {
  const amount = main.value?.amount;
  return amount?.totalBytes ? Math.floor((amount.completedBytes / amount.totalBytes) * 100) : null;
});

/** Закрывает список и возвращает фокус на кнопку, которой его открыли. */
async function closeList(): Promise<void> {
  listOpen.value = false;
  await nextTick();
  toggle.value?.focus();
}

// Окно с вопросом важнее списка: список не должен его заслонять. Открыть его снова можно.
watch(questionOpen, (blocked) => { if (blocked) listOpen.value = false; });
// Показывать пустой список незачем.
watch(() => operations.value.active.length + operations.value.results.length, (count) => { if (!count) listOpen.value = false; });
</script>

<template>
  <footer class="operation-bar" :aria-label="t('operations.label')">
    <template v-if="main">
      <span class="spinner" aria-hidden="true" />
      <span class="name" role="status">{{ titleOf(main) }}<template v-if="server"> · {{ server }}</template></span>
      <span v-if="main.state === 'queued'" class="detail">{{ t("operations.queued") }}</span>
      <span v-else class="detail">{{ percent === null ? elapsed : `${percent}%` }}</span>
      <span v-if="main.cancelling" class="detail">{{ t("operations.cancelling") }}</span>
      <button v-else type="button" class="action" data-shell="cancel-operation" @click="cancel(main)">{{ t("operations.cancel") }}</button>
    </template>
    <span v-else class="idle">{{ t("operations.idle") }}</span>
    <span class="space" />
    <span v-if="running + queued > 1" class="detail" data-shell="operation-summary">{{ t("operations.summary", { running, queued }) }}</span>
    <button
      v-if="main || operations.results.length"
      ref="toggle"
      type="button"
      :class="['action', { attention: attention > 0 }]"
      data-shell="operations"
      :aria-expanded="listOpen"
      @click="listOpen = !listOpen"
    >
      {{ attention > 0 ? t("operations.attention", { count: attention }) : t("operations.open") }}
    </button>
    <ElsewhereMenu v-if="dock.elsewhere.length" />
    <button v-if="dock.shown.length" type="button" class="action" data-shell="dock-toggle" :aria-expanded="dock.visible" :title="dock.visible ? t('dock.hide') : t('dock.show')" @click="dock.toggle">{{ t("dock.summary", { count: dock.shown.length }) }}</button>
    <OperationList v-if="listOpen" @close="closeList" />
  </footer>
</template>

<style scoped>
@layer components {
  .operation-bar {
    position: relative;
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
    flex: none;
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

  .detail {
    flex: none;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .space {
    flex: 1;
  }

  .action {
    flex: none;
    height: 22px;
    padding: 0 8px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;
    white-space: nowrap;

    &:hover {
      background: var(--hover);
    }

    &.attention {
      background: var(--warn-soft);
      color: var(--text);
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
