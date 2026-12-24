<!--
  Рамка экрана со списком: заголовок с кнопками, ход первого чтения, устаревшие
  данные, неполный список и итог действия. Содержимое раздела показывается,
  только когда список прочитан хотя бы раз.
-->
<script setup lang="ts">
import { useI18n } from "vue-i18n";
import { useFormatters } from "../i18n/format";
import type { Notice } from "../lib/notice";
import AppButton from "./AppButton.vue";
import FailureReason from "./FailureReason.vue";
import ScreenHeader from "./ScreenHeader.vue";

const { scope } = defineProps<{
  /** Раздел в пометках `data-…`, по которым части рамки находят проверки. */
  scope: string;
  title: string;
  /** Список прочитан хотя бы раз. */
  ready: boolean;
  /** Что список неполон, словами; `null`, если показано всё. */
  incomplete: string | null;
  readAt: number | null;
  /** Через сколько экран перечитывает список сам. */
  periodMs: number;
  /** Последнее чтение не удалось. */
  failed: boolean;
  /** Сообщение об этом; у причины с кодом оно бывает пустым. */
  error: unknown;
  /** Название этой ошибки; `null` — причина без кода. */
  errorTitle: string | null;
  /** Что сказать, если первое чтение не удалось без известной причины. */
  failedTitle: string;
  notice: Notice | null;
}>();
const emit = defineEmits<{ refresh: []; dismiss: [] }>();
const { t } = useI18n();
const format = useFormatters();

/** Пометка части рамки для проверок интерфейса. */
function mark(part: string): Record<string, string> {
  return { [`data-${scope}`]: part };
}
</script>

<template>
  <div class="list-frame">
    <ScreenHeader :title="title">
      <template #actions>
        <span v-if="readAt" class="muted" v-bind="mark('updated')">{{ t("list.updated", { time: format.time(readAt) }) }}</span>
        <AppButton icon="refresh" v-bind="mark('refresh')" @click="emit('refresh')">{{ t("list.refresh") }}</AppButton>
        <slot v-if="ready" name="actions" />
      </template>
    </ScreenHeader>

    <FailureReason v-if="!ready && failed" :error="error" :title="errorTitle ?? failedTitle" v-bind="mark('failed')">
      <AppButton icon="refresh" v-bind="mark('retry')" @click="emit('refresh')">{{ t("list.retry") }}</AppButton>
    </FailureReason>
    <p v-else-if="!ready" class="muted" role="status" v-bind="mark('reading')">{{ t("list.reading") }}</p>

    <template v-else>
      <slot name="toolbar" />
      <div v-if="failed && readAt" class="stale" v-bind="mark('stale')">
        <p role="status">{{ t("list.stale", { time: format.time(readAt), seconds: format.number(periodMs / 1000) }) }}</p>
        <FailureReason :error="error" :title="errorTitle ?? t('list.staleReason')" />
      </div>
      <p v-if="incomplete" class="warning" role="status" v-bind="mark('truncated')">{{ incomplete }}</p>
      <div v-if="notice" :class="['notice', { failed: notice.failed }]" :role="notice.failed ? 'alert' : 'status'" v-bind="mark('notice')">
        <div class="lines"><p v-for="line in notice.text" :key="line">{{ line }}</p></div>
        <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" v-bind="mark('dismiss-notice')" @click="emit('dismiss')" />
      </div>
      <slot />
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .list-frame {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
    padding: 20px;
    container: list-screen / inline-size;
  }

  .muted {
    color: var(--muted);
  }

  .stale,
  .lines {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  /* Сообщение программы бывает в десятки строк: оно прокручивается, а не вытесняет список. */
  .lines {
    flex: 1;
    max-height: 220px;
    overflow: auto;
    white-space: pre-wrap;
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  .notice {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--info);
    border-radius: 8px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    &.failed {
      border-color: var(--err);
      background: var(--err-soft);
    }
  }
}
</style>
