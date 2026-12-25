<!-- Самые большие файлы измерения, на любой глубине. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { DiskMeasurement } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { isExact, largestFiles } from "./disk";

const { result } = defineProps<{ result: DiskMeasurement }>();
const emit = defineEmits<{ openEntry: [path: string] }>();
const { t } = useI18n();
const format = useFormatters();

const files = computed(() => largestFiles(result));
const columns = computed((): RecordColumn[] => [
  { key: "size", label: t("disk.tree.size") },
  { key: "modified", label: t("disk.tree.modified"), spare: 2 },
  { key: "open", label: "" },
]);
</script>

<template>
  <p v-if="!files.length" class="muted" data-disk="no-files">{{ t("disk.files.none") }}</p>
  <template v-else>
    <RecordTable scope="disk-file" :name-label="t('disk.files.name')" :columns="columns" :rows="files" :key-of="(row) => row.path" :name-of="(row) => row.path" :selected="null" :has-more="false">
      <template #cell="{ row, column }">
        <span v-if="column === 'size'">{{ format.bytes(row.bytes) }}</span>
        <span v-else-if="column === 'modified'" class="muted">{{ row.modifiedAt === null ? t("disk.unknown") : format.dateTime(row.modifiedAt * 1000) }}</span>
        <AppButton v-else-if="isExact(row.path)" variant="quiet" icon="files" :label="t('disk.tree.open')" @click.stop="emit('openEntry', row.path)" />
      </template>
    </RecordTable>
    <p class="muted">{{ t("disk.files.limit", { count: format.number(files.length) }) }}</p>
  </template>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }
}
</style>
