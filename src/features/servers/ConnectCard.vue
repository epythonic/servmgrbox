<!--
  Вкладка сервера, к которому после запуска ещё не подключались или не удалось
  подключиться. Подключение начинает только пользователь. Причина сбоя — своего
  сервера: названа по коду на языке интерфейса, сообщение сервера рядом как есть.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { sessionOf } from "@/shared/api/sessions";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import { useServers } from "./store";

const { server, section } = defineProps<{ server: ServerProfile; section: SectionId }>();
const emit = defineEmits<{ connect: []; edit: [] }>();
const { t } = useI18n();
const servers = useServers();
const bastion = computed(() => servers.find(server.jumpHostId)?.name);
/** Сеанс, подключение которого не удалось; причина лежит в нём. */
const failed = computed(() => {
  const session = sessionOf(server.id);
  return session?.state === "failed" ? session : null;
});
</script>

<template>
  <section class="connect-card" aria-labelledby="connect-title">
    <h1 id="connect-title">{{ server.name }}</h1>
    <p class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></p>
    <h2>{{ t("connect.title") }}</h2>
    <!-- После сбоя слова «ещё не обращалось» были бы неправдой. -->
    <p v-if="!failed">{{ t("connect.text", { host: server.host, section: t(`sections.${section}`) }) }}</p>
    <p v-if="bastion">{{ t("connect.via", { name: bastion }) }}</p>
    <FailureReason v-if="failed" class="failure" :error="failed.failure" data-shell="connect-failure" />
    <div class="actions">
      <AppButton variant="primary" icon="play" data-shell="connect" @click="emit('connect')">{{ t("connect.button") }}</AppButton>
      <!-- После сбоя дело часто в настройках: пароль, адрес, ключ. -->
      <AppButton v-if="failed" icon="edit" data-shell="edit-server" @click="emit('edit')">{{ t("sidebar.edit") }}</AppButton>
    </div>
  </section>
</template>

<style scoped>
@layer components {
  .connect-card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
    width: min(520px, calc(100% - 32px));
    margin: min(14vh, 110px) auto 32px;
    padding: 24px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }

  h1 {
    max-width: 100%;
    overflow-wrap: anywhere;
    font-size: 22px;
    font-weight: 600;
  }

  h2 {
    margin-top: 10px;
    font-size: 14px;
    font-weight: 600;
  }

  .address {
    max-width: 100%;
    overflow-wrap: anywhere;
    color: var(--muted);
    font-family: var(--mono);
  }

  .failure {
    width: 100%;
    margin-top: 6px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }
}
</style>
