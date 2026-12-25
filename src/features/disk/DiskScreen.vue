<!--
  Экран «Место на диске» одного сервера: диски, чем занят выбранный и сколько
  места у контейнеров. Список дисков перечитывается сам, папки измеряются только
  по просьбе. Экран ничего не удаляет: найденное открывается в своих разделах.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { capabilitiesOf } from "@/shared/api/sessions";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import { parentOf } from "@/shared/lib/remote-path";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import ContainerSpace from "./ContainerSpace.vue";
import { nameOf, placesOf, refreshPeriodMs } from "./disk";
import FileSystemTable from "./FileSystemTable.vue";
import MeasurementPanel from "./MeasurementPanel.vue";
import { useDisk } from "./store";
import SystemDetails from "./SystemDetails.vue";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел; его открывает каркас. */
  open: [section: SectionId, target?: SectionTarget];
}>();
const { t } = useI18n();
const store = useDisk();

const state = computed(() => store.stateOf(server.id));
const inMemory = computed(() => state.value.systems?.filter(({ kind, mount }) => kind === "memory" && mount !== "/") ?? []);
const shown = computed(() => state.value.systems?.filter((system) => state.value.memory || !inMemory.value.includes(system)) ?? []);
const chosen = computed(() => state.value.systems?.find((system) => placesOf(system).includes(state.value.place)) ?? null);
const measured = computed(() => state.value.measured.get(state.value.place) ?? null);
const hasContainers = computed(() => {
  const capabilities = capabilitiesOf(server.id);
  return Boolean(capabilities?.docker || capabilities?.podman);
});

/** Показывает запись в «Файлах»: папку — изнутри, файл — в его папке. */
function openEntry(path: string, folder: boolean): void {
  emit("open", "files", folder ? { kind: "folder", path } : { kind: "folder", path: parentOf(path), entry: nameOf(path) });
}

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onBeforeUnmount(() => { store.leave(server.id); });
</script>

<template>
  <ListFrame scope="disk" :title="t('sections.disk')" :ready="state.systems !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="errorText(state.error)" :error-title="null" :failed-title="t('disk.failed')" :notice="state.notice" :data-disk-server="server.id" @refresh="store.read(server.id, false)" @dismiss="store.setNotice(server.id, null)">
    <div class="body" data-disk="body">
      <AppButton v-if="inMemory.length" class="memory" :pressed="state.memory" data-disk="memory" @click="store.show(server.id, { memory: !state.memory })">{{ t("disk.memory", { count: inMemory.length }) }}</AppButton>
      <FileSystemTable :systems="shown" :chosen="chosen?.mount ?? null" @choose="store.choose(server.id, $event)" />
      <SystemDetails v-if="chosen" :system="chosen" :place="state.place" :measured="measured !== null" :measuring="state.measuring" @choose="store.choose(server.id, $event)" @measure="store.measure(server.id, state.place)" @cancel="store.cancel(server.id)" />
      <FailureReason v-if="state.failure" :error="errorText(state.failure.error)" :title="t('disk.measureFailed', { folder: state.failure.folder })" data-disk="measure-failed" />
      <MeasurementPanel v-if="measured" :measured="measured" :folder="state.folder" :tab="state.tab" :busy="state.measuring !== null" @enter="store.show(server.id, { folder: $event })" @tab="store.show(server.id, { tab: $event })" @measure="store.measure(server.id, $event)" @open-entry="openEntry" @open-process="emit('open', 'processes', { kind: 'processes', query: String($event) })" />
      <ContainerSpace v-if="hasContainers" :state="state.containers" @read="store.readContainers(server.id)" @open="emit('open', $event)" />
    </div>
  </ListFrame>
</template>

<style scoped>
@layer components {
  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    overflow: auto;

    > * {
      flex: none;
    }
  }

  .memory {
    align-self: flex-start;
  }
}
</style>
