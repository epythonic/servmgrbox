<!-- Экран «Образы»: запись на каждую метку, поэтому удаляется именно она. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { imageName, visibleImages } from "./containers";
import ResourceScreen from "./ResourceScreen.vue";
import { useContainers } from "./store";

const { server } = defineProps<{ server: ServerProfile }>();
const { t } = useI18n();
const format = useFormatters();
const store = useContainers();

const columns = computed(() => [
  { key: "id", label: t("containers.columns.id"), spare: 2 },
  { key: "size", label: t("containers.columns.size") },
  { key: "created", label: t("containers.columns.created"), spare: 1 },
] as const);
const rows = computed(() => {
  const { items, query } = store.stateOf(server.id).lists.images;
  return visibleImages(items ?? [], query).map((image) => ({
    key: imageName(image),
    ...(image.repository ? {} : { label: `${image.id} (${t("containers.unnamed")})` }),
    cells: {
      id: image.id,
      size: image.sizeBytes === null ? null : format.bytes(image.sizeBytes),
      created: image.createdAt === null ? null : format.dateTime(image.createdAt * 1000),
    },
    removable: true,
  }));
});
</script>

<template>
  <ResourceScreen :server-id="server.id" section="images" :title="t('sections.images')" :create-label="t('containers.actions.pull')" :columns="columns" :rows="rows" />
</template>
