<!-- Вкладка сервера, к которому после запуска ещё не подключались. Подключение начинает только пользователь. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { legacy } from "@/legacy/bridge";
import type { ServerProfile } from "@/shared/api/models";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";

const { server, section } = defineProps<{ server: ServerProfile; section: SectionId }>();
const emit = defineEmits<{ connect: [] }>();
const { t } = useI18n();
const bastion = computed(() => legacy.value.servers.find((item) => item.id === server.jumpHostId)?.name);
</script>

<template>
  <section class="connect-card" aria-labelledby="connect-title">
    <h1 id="connect-title">{{ server.name }}</h1>
    <p class="address">{{ server.username }}@{{ server.host }}<template v-if="server.port !== 22">:{{ server.port }}</template></p>
    <h2>{{ t("connect.title") }}</h2>
    <p>{{ t("connect.text", { host: server.host, section: t(`sections.${section}`) }) }}</p>
    <p v-if="bastion">{{ t("connect.via", { name: bastion }) }}</p>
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

  .app-button {
    margin-top: 10px;
  }
}
</style>
