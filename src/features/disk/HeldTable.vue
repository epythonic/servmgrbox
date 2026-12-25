<!-- Удалённые файлы, место которых ещё держат процессы, со всех дисков сервера. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { DiskMeasurement, HeldFile, HeldProcess } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";

defineProps<{ result: DiskMeasurement }>();
const emit = defineEmits<{ openProcess: [pid: number] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed((): RecordColumn[] => [
  { key: "size", label: t("disk.tree.size") },
  { key: "process", label: t("disk.held.process") },
  { key: "disk", label: t("disk.held.disk"), spare: 2 },
]);

/** Ключ строки: удалённых файлов с одним путём бывает несколько. */
function keyOf({ path, bytes, processes }: HeldFile): string {
  return [path, bytes, ...processes.map(({ pid }) => pid)].join("\n");
}

/** Имя процесса с номером. */
function titleOf({ name, pid }: HeldProcess): string {
  return name === null ? String(pid) : `${name} (${String(pid)})`;
}
</script>

<template>
  <p v-if="!result.held.length" class="muted" data-disk="no-held">{{ result.gap ? t("disk.held.noneOwn") : t("disk.held.none") }}</p>
  <template v-else>
    <p>{{ t("disk.held.text") }}</p>
    <RecordTable scope="disk-held" :name-label="t('disk.held.name')" :columns="columns" :rows="result.held" :key-of="keyOf" :name-of="(row) => row.path" :selected="null" :has-more="false">
      <template #cell="{ row, column }">
        <span v-if="column === 'size'">{{ format.bytes(row.bytes) }}</span>
        <span v-else-if="column === 'process'" class="processes">
          <button v-for="process in row.processes" :key="process.pid" type="button" class="link" :aria-label="t('disk.held.open', { name: titleOf(process) })" :data-disk-process="process.pid" @click.stop="emit('openProcess', process.pid)">{{ titleOf(process) }}</button>
          <span v-if="row.holders > row.processes.length" class="muted">{{ t("disk.held.more", { count: format.number(row.holders - row.processes.length) }) }}</span>
        </span>
        <span v-else class="muted">{{ row.mounts[0] ?? t("disk.unknown") }}</span>
      </template>
    </RecordTable>
  </template>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .processes {
    display: flex;
    gap: 12px;
  }

  .link {
    color: var(--acc);
    cursor: pointer;

    &:hover {
      text-decoration: underline;
    }
  }
}
</style>
