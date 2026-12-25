<!--
  Что касается всех ключей сразу: помеха, из-за которой sshd не примет ни
  одного, чужой сервер SSH и неизвестные настройки. Неизвестное названо
  неизвестным, а не обычным.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { KeyList, KeySettings } from "@/shared/api/models";
import AppButton from "@/shared/ui/AppButton.vue";

const { list, settings } = defineProps<{
  list: KeyList;
  /** Ответ о настройках sshd; `null`, пока его нет. */
  settings: KeySettings | null;
  /** Настройки сейчас читаются. */
  reading: boolean;
}>();
const emit = defineEmits<{ again: []; /** Показать этот путь в его папке. */ folder: [path: string] }>();
const { t } = useI18n();

/** Путь, права которого мешают; `null`, если дело не в правах. */
const path = computed(() => (list.obstacle && "path" in list.obstacle ? list.obstacle.path : null));
const obstacle = computed(() => {
  const { obstacle: found } = list;
  if (!found) return null;
  if (found.kind === "pubkeyOff") return t("keys.obstacle.pubkeyOff");
  if (found.kind === "otherFile") return t("keys.obstacle.otherFile", { files: found.files.join(", ") });
  return t(`keys.obstacle.${found.kind}`, { path: found.path });
});
/** Почему настройки неизвестны. О чужом сервере SSH сказано отдельно. */
const gap = computed(() => {
  if (settings?.status !== "unknown" || settings.reason === "notOpenSsh") return null;
  return { reason: settings.reason, detail: settings.detail };
});
/** Замечания о входе, которые следуют из прочитанных настроек. */
const notes = computed(() => {
  if (settings?.status !== "read") return [];
  const { keyAlone, keyCommand, pubkey } = settings.settings;
  return [...(pubkey && !keyAlone ? [t("keys.settings.notAlone")] : []), ...(keyCommand ? [t("keys.settings.keyCommand")] : [])];
});
</script>

<template>
  <div v-if="obstacle" class="failure" role="alert" data-keys="obstacle">
    <!-- Права мешают только при StrictModes: без настроек это предположение. -->
    <strong>{{ t(path && settings?.status !== "read" ? "keys.obstacle.titleUsual" : "keys.obstacle.title") }}</strong>
    <p>{{ obstacle }}</p>
    <AppButton v-if="path" icon="folder" data-keys="open-folder" @click="emit('folder', path)">{{ t("keys.obstacle.open") }}</AppButton>
  </div>
  <p v-if="list.program !== 'openssh'" class="warning" role="status" data-keys="program">{{ t(`keys.program.${list.program}`) }}</p>
  <div v-else-if="gap" class="warning" role="status" data-keys="settings-unknown">
    <p>{{ t(`keys.settings.${gap.reason}`) }} {{ t("keys.settings.note") }}</p>
    <p v-if="gap.detail" class="detail">{{ t("operations.serverMessage") }}: {{ gap.detail }}</p>
    <AppButton icon="refresh" :disabled="reading" data-keys="settings-again" @click="emit('again')">{{ t(reading ? "keys.settings.reading" : "keys.settings.again") }}</AppButton>
  </div>
  <p v-for="note in notes" :key="note" class="warning" role="status" data-keys="settings-note">{{ note }}</p>
  <p v-if="list.keys.some((key) => key.own === 'unknown')" class="warning" role="status" data-keys="own-unknown">{{ t("keys.ownUnknown") }}</p>
</template>

<style scoped>
@layer components {
  .warning,
  .failure {
    flex: none;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  div:is(.warning, .failure) {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
  }

  .failure {
    border: 1px solid var(--err);
    background: var(--err-soft);
    color: var(--text);

    & strong {
      color: var(--err);
      font-weight: 600;
    }
  }

  .detail {
    color: var(--text);
    white-space: pre-wrap;
  }
}
</style>
