<!-- Экран «Сети контейнеров». Встроенные сети отмечены, и удалить их не предлагается. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { visibleNamed } from "./containers";
import ResourceScreen from "./ResourceScreen.vue";
import { useContainers } from "./store";

const { server } = defineProps<{ server: ServerProfile }>();
const { t } = useI18n();
const store = useContainers();

const columns = computed(() => [
  { key: "driver", label: t("containers.columns.driver") },
  { key: "scope", label: t("containers.columns.scope"), spare: 1 },
  { key: "id", label: t("containers.columns.id"), spare: 2 },
] as const);
const rows = computed(() => {
  const { items, query } = store.stateOf(server.id).lists.networks;
  return visibleNamed(items ?? [], query).map((network) => ({
    key: network.name,
    ...(network.builtin ? { label: `${network.name} (${t("containers.builtin")})` } : {}),
    cells: { driver: network.driver, scope: network.scope, id: network.id.slice(0, 12) },
    removable: !network.builtin,
  }));
});
</script>

<template>
  <ResourceScreen :server-id="server.id" section="networks" :title="t('sections.container-networks')" :create-label="t('containers.actions.createNetwork')" :columns="columns" :rows="rows" />
</template>
