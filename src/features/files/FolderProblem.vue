<!--
  Причина, по которой папку не удалось прочитать: по коду на языке интерфейса,
  сообщение сервера рядом как есть. Путь экрана остаётся на месте, так что
  отсюда можно подняться выше, повторить чтение или уйти в терминал.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { describeFileFailure, fileFailureOf } from "@/shared/lib/file-failure";
import AppButton from "@/shared/ui/AppButton.vue";

const { error, user, atRoot } = defineProps<{
  /** Ошибка чтения папки как есть. */
  error: unknown;
  /** Пользователь, от имени которого приложение читает папки. */
  user: string;
  /** Открыт корень: подниматься некуда. */
  atRoot: boolean;
}>();
const emit = defineEmits<{ retry: []; up: []; terminal: [] }>();
const { t } = useI18n();
const failure = computed(() => describeFileFailure(error));
const denied = computed(() => fileFailureOf(error)?.reason === "permissionDenied");
</script>

<template>
  <div class="problem" role="alert" data-files="problem">
    <strong>{{ failure.coded ? t(failure.key, failure.params) : t("files.problem.title") }}</strong>
    <span v-if="denied">{{ t("files.problem.noRights", { user }) }}</span>
    <template v-if="failure.detail">
      <span class="caption">{{ t("files.failure.detail") }}</span>
      <code class="detail" data-files="problem-detail">{{ failure.detail }}</code>
    </template>
    <div class="actions">
      <AppButton v-if="denied" icon="terminal" data-files="open-terminal" @click="emit('terminal')">{{ t("files.problem.openTerminal") }}</AppButton>
      <AppButton v-if="!atRoot" icon="back" data-files="problem-up" @click="emit('up')">{{ t("files.problem.up") }}</AppButton>
      <AppButton icon="refresh" data-files="retry" @click="emit('retry')">{{ t("files.problem.retry") }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .problem {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 16px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .caption {
    color: var(--muted);
    font-size: 13px;
  }

  .detail {
    font-family: var(--mono);
    font-size: 13px;
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
}
</style>
