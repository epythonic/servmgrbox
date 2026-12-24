<!-- Экран «Тома»: где лежат данные и пользуется ли ими какой-нибудь контейнер. -->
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
  { key: "usage", label: t("containers.columns.usage") },
  { key: "driver", label: t("containers.columns.driver"), spare: 1 },
  { key: "mountpoint", label: t("containers.columns.mountpoint"), spare: 2 },
] as const);
const rows = computed(() => {
  const { items, query } = store.stateOf(server.id).lists.volumes;
  return visibleNamed(items ?? [], query).map((volume) => ({
    key: volume.name,
    cells: { usage: volume.inUse === null ? null : t(volume.inUse ? "containers.yes" : "containers.no"), driver: volume.driver, mountpoint: volume.mountpoint },
    removable: true,
  }));
});
</script>

<template>
  <ResourceScreen :server-id="server.id" section="volumes" :title="t('sections.volumes')" :create-label="t('containers.actions.createVolume')" :columns="columns" :rows="rows" />
</template>
