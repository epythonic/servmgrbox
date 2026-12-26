<!--
  Список операций: что выполняется и что ждёт на каждом сервере, с отменой
  каждой операции; ниже — итоги действий (`OperationResults.vue`).
  Панель не модальная и не лежит в верхнем слое: она не должна заслонять окна
  с вопросами и не забирает Escape, пока такое окно открыто.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { cancelOperation, operations } from "@/shared/api/operations";
import { formatBytes } from "@/shared/lib/format-bytes";
import { formatElapsed } from "@/shared/lib/format-duration";
import type { Operation } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import OperationResults from "./OperationResults.vue";
import { useClock, useOperationTexts } from "./operations";
import { questionOpen } from "@/shared/lib/questions";

/** Сколько операций показано; об остальных сказано числом. */
const shownLimit = 50;

const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const { titleOf, serverName, cancel } = useOperationTexts();
const panel = useTemplateRef("panel");
const now = useClock(() => operations.value.active.length > 0);

/** Операции по серверам, в порядке первой операции каждого сервера. */
const groups = computed(() => {
  const byServer = new Map<string, Operation[]>();
  for (const operation of operations.value.active.slice(0, shownLimit)) {
    const key = operation.serverId ?? "";
    byServer.set(key, [...(byServer.get(key) ?? []), operation]);
  }
  return [...byServer].map(([serverId, items]) => ({
    serverId,
    name: serverName(serverId) || t("operations.list.noServer"),
    items,
    queued: items.filter((operation) => operation.state === "queued"),
  }));
});
const hidden = computed(() => Math.max(0, operations.value.active.length - shownLimit));

/** Что видно справа от операции: «ждёт», ход передачи или время. */
function progressOf(operation: Operation): string {
  if (operation.state === "queued") return t("operations.queued");
  const amount = operation.amount;
  if (amount?.totalBytes) return t("operations.transferred", { done: formatBytes(amount.completedBytes), total: formatBytes(amount.totalBytes) });
  return operation.startedAt ? formatElapsed((now.value - operation.startedAt) / 1000) : "";
}

/** Доля переданного, от 0 до 1; `null`, пока объём неизвестен. */
function shareOf(operation: Operation): number | null {
  return operation.amount?.totalBytes ? Math.min(1, operation.amount.completedBytes / operation.amount.totalBytes) : null;
}

/** Отменяет ожидающие операции сервера: на сервер они не уходили. */
function cancelQueued(items: readonly Operation[]): void {
  for (const operation of items) cancelOperation(operation.id);
}

/** Escape закрывает список, если его не ждёт окно с вопросом: тогда клавиша принадлежит окну. */
function onKeydown(event: KeyboardEvent): void {
  if (event.key === "Escape" && !questionOpen.value) emit("close");
}

onMounted(() => {
  window.addEventListener("keydown", onKeydown);
  panel.value?.focus();
});
onBeforeUnmount(() => { window.removeEventListener("keydown", onKeydown); });
</script>

<template>
  <section ref="panel" class="operation-list" tabindex="-1" role="region" :aria-label="t('operations.list.title')" data-shell="operation-list">
    <header class="head">
      <h2>{{ t("operations.list.title") }}</h2>
      <AppButton variant="quiet" icon="close" :label="t('operations.list.close')" data-shell="close-operations" @click="emit('close')" />
    </header>
    <div class="scroll">
      <p v-if="!groups.length" class="empty">{{ t("operations.list.empty") }}</p>
      <template v-else>
        <h3>{{ t("operations.list.active") }}</h3>
        <section v-for="group in groups" :key="group.serverId" class="group" :data-operation-server="group.serverId">
          <div class="group-head">
            <strong>{{ group.name }}</strong>
            <button v-if="group.queued.length > 1" type="button" class="link" data-shell="cancel-queued" @click="cancelQueued(group.queued)">
              {{ t("operations.list.cancelQueued", { count: group.queued.length }) }}
            </button>
          </div>
          <ul>
            <li v-for="operation in group.items" :key="operation.id" class="row" :data-operation="operation.command" :data-state="operation.state">
              <span v-if="operation.state === 'running'" class="spinner" aria-hidden="true" />
              <AppIcon v-else name="clock" :size="14" class="waiting" />
              <span class="title">{{ titleOf(operation) }}</span>
              <span class="progress">{{ operation.cancelling ? t("operations.cancelling") : progressOf(operation) }}</span>
              <AppButton v-if="!operation.cancelling" variant="quiet" icon="close" :label="t('operations.list.cancelOne', { name: titleOf(operation) })" data-shell="cancel-one" @click="cancel(operation)" />
              <span v-if="shareOf(operation) !== null" class="meter" aria-hidden="true"><span :style="{ inlineSize: `${(shareOf(operation) ?? 0) * 100}%` }" /></span>
            </li>
          </ul>
        </section>
        <p v-if="hidden" class="more">{{ t("operations.list.more", { count: hidden }) }}</p>
      </template>
      <OperationResults />
    </div>
  </section>
</template>

<style scoped>
@layer components {
  .operation-list {
    position: absolute;
    z-index: 150;
    right: 8px;
    bottom: calc(100% + 6px);
    display: flex;
    flex-direction: column;
    width: min(520px, calc(100vw - 16px));
    max-height: min(60vh, calc(100vh - var(--titlebar-height) - var(--operation-bar-height) - 20px));
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    box-shadow: var(--shadow);
    font-size: 13px;

    &:focus-visible {
      outline: none;
    }
  }

  .head {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    padding: 8px 8px 8px 14px;
    border-bottom: 1px solid var(--line);

    h2 {
      font-size: 14px;
      font-weight: 600;
    }
  }

  .scroll {
    min-height: 0;
    padding: 10px 8px 12px 14px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  h3 {
    color: var(--muted);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  .group {
    margin-top: 8px;
  }

  .group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    min-height: 26px;
    padding-right: 6px;
  }

  .link {
    padding: 2px 6px;
    border-radius: 4px;
    color: var(--acc);
    font-weight: 600;

    &:hover {
      background: var(--hover);
    }
  }

  ul {
    list-style: none;
  }

  .row {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto 30px;
    align-items: center;
    column-gap: 8px;
    min-height: 32px;
  }

  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--line-strong);
    border-top-color: var(--acc);
    border-radius: 50%;
    animation: turn 0.9s linear infinite;
  }

  .waiting {
    color: var(--muted);
  }

  .title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .progress {
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .meter {
    grid-column: 2 / 4;
    height: 3px;
    margin-bottom: 4px;
    overflow: hidden;
    border-radius: 2px;
    background: var(--line);

    span {
      display: block;
      height: 100%;
      background: var(--acc);
    }
  }

  .empty,
  .more {
    color: var(--muted);
  }
}

@keyframes turn {
  to {
    transform: rotate(360deg);
  }
}
</style>
