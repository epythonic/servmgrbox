<!--
  Причина сбоя: подключения — по коду на языке интерфейса, любая другая — своим
  текстом. Сообщение системы или сервера стоит рядом как есть, обычным текстом:
  разметкой оно не становится.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { describeFailure } from "../lib/connection-failure";
import { attemptLines } from "../lib/login-advice";

const { error, title = undefined } = defineProps<{
  /** Ошибка бэкенда или интерфейса как есть. */
  error: unknown;
  /** Заголовок для причины без кода; по умолчанию «Подключиться не удалось». */
  title?: string;
}>();
const { t } = useI18n();
const failure = computed(() => describeFailure(error));
</script>

<template>
  <div class="failure-reason" role="alert">
    <strong>{{ failure.coded ? t(failure.key, failure.params) : (title ?? t("connect.failure.other")) }}</strong>
    <span v-if="failure.coded && failure.target">{{ t("connect.failure.via", { target: failure.target, server: failure.params.server }) }}</span>
    <template v-if="failure.coded && failure.login">
      <span v-for="line in attemptLines(failure.login)" :key="line" data-shell="failure-login">{{ line }}</span>
    </template>
    <template v-if="failure.detail">
      <span class="caption">{{ t("connect.failure.detail") }}</span>
      <code class="detail" data-shell="failure-detail">{{ failure.detail }}</code>
    </template>
    <div v-if="$slots.default" class="actions"><slot /></div>
  </div>
</template>

<style scoped>
@layer components {
  .failure-reason {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;

    strong {
      color: var(--err);
      font-weight: 600;
    }
  }

  .caption {
    color: var(--muted);
    font-size: 12px;
  }

  .detail {
    font-family: var(--mono);
    font-size: 12px;
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    gap: 8px;
    margin-top: 4px;
  }
}
</style>
