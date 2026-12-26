<!-- Таблица файловых систем: где подключена, сколько занято, доступно и сколько осталось inode. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FileSystem } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { fullPercent, troublesOf } from "@/shared/lib/file-systems";
import MeterBar from "@/shared/ui/MeterBar.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";

defineProps<{
  systems: readonly FileSystem[];
  /** Главное место выбранной файловой системы. */
  chosen: string | null;
}>();
const emit = defineEmits<{ choose: [mount: string] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed((): RecordColumn[] => [
  { key: "used", label: t("disk.columns.used") },
  { key: "free", label: t("disk.columns.free"), spare: 1 },
  { key: "inodes", label: t("disk.columns.inodes"), spare: 2 },
  { key: "type", label: t("disk.columns.type"), spare: 3 },
]);
</script>

<template>
  <RecordTable scope="disk" :name-label="t('disk.columns.mount')" :columns="columns" :rows="systems" :key-of="(row) => row.mount" :name-of="(row) => row.mount" :selected="chosen" :has-more="false" @select="emit('choose', $event)">
    <template #cell="{ row, column }">
      <template v-if="column === 'used'">
        <span v-if="row.space" class="used">
          <MeterBar :share="row.space.percent / 100" :tone="troublesOf(row).includes('space') ? 'warn' : 'normal'" :label="t('disk.meter', { mount: row.mount })" />
          <span :class="{ warn: troublesOf(row).includes('space') }">{{ format.percent(row.space.percent) }}</span>
          <span class="muted">{{ t("disk.usedOf", { used: format.bytes(row.space.usedBytes), total: format.bytes(row.space.totalBytes) }) }}</span>
        </span>
        <span v-else :class="row.silent ? 'warn' : 'muted'">{{ row.silent ? t("disk.silent") : t("disk.unknown") }}</span>
      </template>
      <span v-else-if="column === 'free'" :class="{ muted: !row.space }">{{ row.space ? format.bytes(row.space.availableBytes) : t("disk.unknown") }}</span>
      <span v-else-if="column === 'inodes'" :class="row.inodes && row.inodes.percent > fullPercent ? 'warn' : 'muted'">{{ row.inodes ? format.percent(row.inodes.percent) : t("disk.unknown") }}</span>
      <span v-else class="muted">{{ t(`disk.kinds.${row.kind}`, { type: row.fileSystem }) }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .used {
    display: flex;
    align-items: center;
    gap: 10px;

    .meter-bar {
      width: 90px;
    }
  }

  .muted {
    color: var(--muted);
  }

  .warn {
    color: var(--warn);
    font-weight: 600;
  }
}
</style>
