<!-- Результат измерения: насколько он полон, сверка с занятым и три списка под ней. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import { diskTabs, type DiskTab, type Measured } from "./disk";
import FileTable from "./FileTable.vue";
import FolderTree from "./FolderTree.vue";
import HeldTable from "./HeldTable.vue";
import MeasurementNotes from "./MeasurementNotes.vue";

const { measured } = defineProps<{
  measured: Measured;
  /** Открытая папка дерева. */
  folder: string;
  tab: DiskTab;
  /** Сервер сейчас что-то измеряет: второе измерение не начать. */
  busy: boolean;
}>();
const emit = defineEmits<{
  enter: [folder: string];
  tab: [tab: DiskTab];
  measure: [folder: string];
  openEntry: [path: string, folder: boolean];
  openProcess: [pid: number];
}>();
const { t } = useI18n();
const format = useFormatters();

const result = computed(() => measured.result);
</script>

<template>
  <PanelBox :title="t('disk.result.title', { folder: result.folder })" data-disk="result">
    <p class="muted" data-disk="when">{{ t("disk.result.when", { time: format.time(measured.at), count: format.number(result.walked) }) }}</p>
    <MeasurementNotes :result="result" />
    <div class="tabs" role="group" :aria-label="t('disk.tabs.label')">
      <AppButton v-for="item in diskTabs" :key="item" :pressed="tab === item" :data-disk-tab="item" @click="emit('tab', item)">{{ t(`disk.tabs.${item}`, { count: result.held.length }) }}</AppButton>
    </div>
    <FolderTree v-if="tab === 'folders'" :key="folder" :measured="measured" :folder="folder" :busy="busy" @enter="emit('enter', $event)" @measure="emit('measure', $event)" @open-entry="(path, inside) => emit('openEntry', path, inside)" />
    <FileTable v-else-if="tab === 'files'" :result="result" @open-entry="emit('openEntry', $event, false)" />
    <HeldTable v-else :result="result" @open-process="emit('openProcess', $event)" />
  </PanelBox>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
}
</style>
