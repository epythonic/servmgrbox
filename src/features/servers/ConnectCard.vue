<!--
  Вкладка сервера, к которому после запуска ещё не подключались или не удалось
  подключиться. Подключение начинает только пользователь. Причина сбоя — своего
  сервера: названа по коду на языке интерфейса, сообщение сервера рядом как есть.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { legacy } from "@/legacy/bridge";
import type { ServerProfile } from "@/shared/api/models";
import { sessionOf } from "@/shared/api/sessions";
import { describeFailure } from "@/shared/lib/connection-failure";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";

const { server, section } = defineProps<{ server: ServerProfile; section: SectionId }>();
const emit = defineEmits<{ connect: [] }>();
const { t } = useI18n();
const bastion = computed(() => legacy.value.servers.find((item) => item.id === server.jumpHostId)?.name);
/** Причина последнего сбоя подключения к этому серверу. */
const failure = computed(() => {
  const session = sessionOf(server.id);
  return session?.state === "failed" ? describeFailure(session.failure) : null;
});
</script>

<template>
  <section class="connect-card" aria-labelledby="connect-title">
    <h1 id="connect-title">{{ server.name }}</h1>
    <p class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></p>
    <h2>{{ t("connect.title") }}</h2>
    <!-- После сбоя слова «ещё не обращалось» были бы неправдой. -->
    <p v-if="!failure">{{ t("connect.text", { host: server.host, section: t(`sections.${section}`) }) }}</p>
    <p v-if="bastion">{{ t("connect.via", { name: bastion }) }}</p>
    <div v-if="failure" class="failure" role="alert" data-shell="connect-failure">
      <strong>{{ failure.coded ? t(failure.key, failure.params) : t("connect.failure.other") }}</strong>
      <span v-if="failure.coded && failure.target">{{ t("connect.failure.via", { target: failure.target, server: failure.params.server }) }}</span>
      <template v-if="failure.detail">
        <span class="caption">{{ t("connect.failure.detail") }}</span>
        <!-- Текст сервера: показан как есть, без перевода и без разметки. -->
        <code class="detail" data-shell="connect-failure-detail">{{ failure.detail }}</code>
      </template>
    </div>
    <AppButton variant="primary" icon="play" data-shell="connect" @click="emit('connect')">{{ t("connect.button") }}</AppButton>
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
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100%;
    margin-top: 6px;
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

  .app-button {
    margin-top: 10px;
  }
}
</style>
