<!--
  Общая рамка экранов контейнеров: заголовок с кнопками, ход первого чтения,
  устаревшие данные, неполный список и итог действия. Содержимое раздела
  показывается, только когда список прочитан хотя бы раз.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { describeContainerFailure, isContainerFailure } from "@/shared/lib/container-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import { refreshPeriodMs } from "./containers";
import type { Notice } from "./store";

const { error } = defineProps<{
  title: string;
  /** Список прочитан хотя бы раз. */
  ready: boolean;
  /** Сколько записей в списке. */
  total: number;
  truncated: boolean;
  readAt: number | null;
  /** Ошибка последнего чтения. */
  error: unknown;
  notice: Notice | null;
}>();
const emit = defineEmits<{ refresh: []; dismiss: [] }>();
const { t } = useI18n();
const format = useFormatters();

/** Ошибка с известной причиной приходит кодом: заголовком становится её название. */
const failure = computed(() => describeContainerFailure(error));
const failureTitle = computed(() => (failure.value.coded ? t(failure.value.key, failure.value.params) : undefined));
/** То же для общего показа ошибки: у отказа с кодом остаётся только сообщение программы. */
const shownError = computed(() => (isContainerFailure(error) ? error.detail : error));
</script>

<template>
  <div class="list-frame">
    <ScreenHeader :title="title">
      <template #actions>
        <span v-if="readAt" class="muted" data-containers="updated">{{ t("containers.updated", { time: format.time(readAt) }) }}</span>
        <AppButton icon="refresh" data-containers="refresh" @click="emit('refresh')">{{ t("containers.refresh") }}</AppButton>
        <slot v-if="ready" name="actions" />
      </template>
    </ScreenHeader>

    <FailureReason v-if="!ready && error" :error="shownError" :title="failureTitle ?? t('containers.failed')" data-containers="failed">
      <AppButton icon="refresh" data-containers="retry" @click="emit('refresh')">{{ t("containers.retry") }}</AppButton>
    </FailureReason>
    <p v-else-if="!ready" class="muted" role="status" data-containers="reading">{{ t("containers.reading") }}</p>

    <template v-else>
      <slot name="toolbar" />
      <div v-if="error && readAt" class="stale" data-containers="stale">
        <p role="status">{{ t("containers.stale", { time: format.time(readAt), seconds: format.number(refreshPeriodMs / 1000) }) }}</p>
        <FailureReason :error="shownError" :title="failureTitle ?? t('containers.staleReason')" />
      </div>
      <p v-if="truncated" class="warning" role="status" data-containers="truncated">{{ t("containers.truncated", { count: format.number(total) }) }}</p>
      <div v-if="notice" :class="['notice', { failed: notice.failed }]" :role="notice.failed ? 'alert' : 'status'" data-containers="notice">
        <div class="lines"><p v-for="line in notice.text" :key="line">{{ line }}</p></div>
        <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-containers="dismiss-notice" @click="emit('dismiss')" />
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
    container: containers-screen / inline-size;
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

  .lines {
    flex: 1;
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
