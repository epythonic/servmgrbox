<!--
  Вопрос о ключе сервера: незнакомом или сменившемся. Фокус стоит на отказе:
  вопрос приходит и от фоновой операции, и Enter, нажатый не глядя, не должен
  ничего записать. При смене ключа отказ ещё и главная кнопка.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useServers } from "@/features/servers/store";
import type { HostKeyMismatch, HostKeyUnknown } from "@/shared/lib/question-gate";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";

const { question } = defineProps<{
  question: { kind: "trust"; key: HostKeyUnknown; serverId: string } | { kind: "replace"; key: HostKeyMismatch; serverId: string };
}>();
const emit = defineEmits<{ answer: [agreed: boolean] }>();
const { t } = useI18n();
const servers = useServers();

const changed = computed(() => question.kind === "replace");
const server = computed(() => servers.find(question.serverId));
/**
 * Сервер, к которому подключались, если ключ не его: вопрос тогда о
 * промежуточном сервере, и ему нужно другое имя.
 */
const via = computed(() => {
  const target = server.value;
  return target && (target.host !== question.key.host || target.port !== question.key.port) ? target.name : null;
});
const title = computed(() => t(changed.value ? "questions.hostKey.changedTitle" : "questions.hostKey.newTitle", { name: via.value ? question.key.host : servers.nameOf(question.serverId) }));
const previous = computed(() => (question.kind === "replace" ? question.key.oldFingerprints : []));
const presented = computed(() => (question.kind === "replace" ? question.key.newFingerprint : question.key.fingerprint));
</script>

<template>
  <ModalDialog sticky :label="title" data-question="host-key" @close="emit('answer', false)">
    <div class="question">
      <h2>{{ title }}</h2>
      <p>{{ t(changed ? "questions.hostKey.changedText" : "questions.hostKey.newText") }}</p>
      <p v-if="via">{{ t("questions.hostKey.via", { name: via }) }}</p>
      <dl>
        <dt>{{ t("questions.hostKey.address") }}</dt>
        <dd data-question="address">{{ question.key.host }}:{{ question.key.port }}</dd>
        <dt>{{ t("questions.hostKey.type") }}</dt>
        <dd>{{ question.key.keyType }}</dd>
        <template v-if="previous.length">
          <dt>{{ t("questions.hostKey.previous", previous.length) }}</dt>
          <dd v-for="fingerprint in previous" :key="fingerprint" data-question="previous">{{ fingerprint }}</dd>
        </template>
        <dt>{{ t(changed ? "questions.hostKey.presented" : "questions.hostKey.fingerprint") }}</dt>
        <dd data-question="fingerprint">{{ presented }}</dd>
      </dl>
      <p class="muted">{{ t(changed ? "questions.hostKey.changedCheck" : "questions.hostKey.newCheck") }}</p>
      <div class="actions">
        <AppButton autofocus :variant="changed ? 'primary' : 'plain'" data-question="refuse" @click="emit('answer', false)">{{ t(changed ? "questions.hostKey.keep" : "questions.hostKey.refuse") }}</AppButton>
        <AppButton :variant="changed ? 'plain' : 'primary'" :class="{ danger: changed }" data-question="agree" @click="emit('answer', true)">{{ t(changed ? "questions.hostKey.replace" : "questions.hostKey.trust") }}</AppButton>
      </div>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .question {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    overflow: auto;
    line-height: 1.5;
  }

  h2 {
    overflow-wrap: anywhere;
    font-size: 17px;
    font-weight: 600;
  }

  dl {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg);
  }

  dt {
    color: var(--muted);
    font-size: 13px;

    &:not(:first-child) {
      margin-top: 8px;
    }
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
    font: 13px var(--mono);
    user-select: text;
  }

  .muted {
    color: var(--muted);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;

    & .danger {
      border-color: var(--err);
      color: var(--err);
    }
  }
}
</style>
