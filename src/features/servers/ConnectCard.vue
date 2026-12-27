<!--
  Вкладка сервера, к которому после запуска ещё не подключались или не удалось
  подключиться. Подключение начинает только пользователь. Причина сбоя — своего
  сервера: названа по коду на языке интерфейса, сообщение сервера рядом как есть.
  Отклонённый вход исправляют кнопками здесь же: форма открывается сразу на
  нужном поле и для того сервера, который отказал.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { sessionOf } from "@/shared/api/sessions";
import type { SectionId } from "@/shared/sections";
import { connectionFailureOf } from "@/shared/lib/connection-failure";
import { loginAdvice, type LoginCorrection } from "@/shared/lib/login-advice";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import RejectedLogin from "./RejectedLogin.vue";
import { useServers } from "./store";

const { server, section } = defineProps<{ server: ServerProfile; section: SectionId }>();
const emit = defineEmits<{ connect: []; edit: [serverId: string, correction?: LoginCorrection] }>();
const { t } = useI18n();
const servers = useServers();
const bastion = computed(() => servers.find(server.jumpHostId)?.name);
/** Сеанс, подключение которого не удалось; причина лежит в нём. */
const failed = computed(() => {
  const session = sessionOf(server.id);
  return session?.state === "failed" ? session : null;
});
/** Чем входили, если вход отклонён. При промежуточном сервере это может быть его вход. */
const attempt = computed(() => (failed.value ? connectionFailureOf(failed.value.failure)?.login ?? null : null));
/** Чем это исправить. Удалённый с тех пор сервер исправлять негде. */
const fixes = computed(() => (attempt.value && servers.find(attempt.value.serverId) ? loginAdvice(attempt.value).fixes : []));
</script>

<template>
  <section class="connect-card" aria-labelledby="connect-title">
    <h1 id="connect-title">{{ server.name }}</h1>
    <p class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></p>
    <h2>{{ t("connect.title") }}</h2>
    <!-- После сбоя об этом говорит его причина. -->
    <p v-if="!failed">{{ t("connect.text", { host: server.host, section: t(`sections.${section}`) }) }}</p>
    <p v-if="bastion">{{ t("connect.via", { name: bastion }) }}</p>
    <FailureReason v-if="failed" class="failure" :error="failed.failure" data-shell="connect-failure" />
    <RejectedLogin v-if="attempt" :attempt="attempt" />
    <div class="actions">
      <AppButton variant="primary" icon="play" data-shell="connect" @click="emit('connect')">{{ t("connect.button") }}</AppButton>
      <!-- После сбоя дело часто в настройках: пароль, адрес, ключ. Предложенный способ входа их не заменяет. -->
      <template v-if="attempt && fixes.length">
        <AppButton v-for="fix in fixes" :key="fix.name" :data-login-fix="fix.name" @click="emit('edit', attempt.serverId, fix.correction)">{{ t(`connect.login.fix.${fix.name}`) }}</AppButton>
      </template>
      <AppButton v-if="failed && !fixes.some(({ name }) => name === 'username')" icon="edit" data-shell="edit-server" @click="emit('edit', attempt?.serverId ?? server.id)">{{ t("sidebar.edit") }}</AppButton>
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
