<!--
  Место образов, контейнеров, томов и кэша сборки словами Docker или Podman.
  Читается по просьбе: на большом сервере программа считает размеры минутами.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { ContainerUsageKind } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describeContainerFailure } from "@/shared/lib/container-failure";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import PanelBox from "@/shared/ui/PanelBox.vue";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import type { ContainersState } from "./store";

const { state } = defineProps<{ state: ContainersState }>();
const emit = defineEmits<{ read: []; open: [section: SectionId] }>();
const { t } = useI18n();
const format = useFormatters();

/** Виды, которые программа называет по-английски, и разделы, где на них можно посмотреть. */
const known: Readonly<Record<string, { name: "images" | "containers" | "volumes" | "cache"; section?: SectionId }>> = {
  Images: { name: "images", section: "images" },
  Containers: { name: "containers", section: "containers" },
  "Local Volumes": { name: "volumes", section: "volumes" },
  "Build Cache": { name: "cache" },
};

const columns = computed((): RecordColumn[] => [
  { key: "size", label: t("disk.containers.columns.size") },
  { key: "reclaimable", label: t("disk.containers.columns.reclaimable") },
  { key: "count", label: t("disk.containers.columns.count"), spare: 1 },
  { key: "active", label: t("disk.containers.columns.active"), spare: 2 },
]);
const failure = computed(() => describeContainerFailure(state.error));

/** Название вида на языке интерфейса; незнакомый остаётся как есть. */
function titleOf({ name }: ContainerUsageKind): string {
  const kind = known[name];
  return kind ? t(`disk.containers.kinds.${kind.name}`) : name;
}

/** Открывает раздел вида; у кэша сборки его нет. */
function open(name: string): void {
  const section = known[name]?.section;
  if (section) emit("open", section);
}

/** Число или «нет данных». */
function numberOf(value: number | null): string {
  return value === null ? t("disk.unknown") : format.number(value);
}
</script>

<template>
  <PanelBox :title="t('disk.containers.title')" data-disk="containers">
    <template #actions>
      <AppButton icon="refresh" :disabled="state.reading" data-disk="containers-read" @click="emit('read')">{{ state.usage ? t("disk.containers.again") : t("disk.containers.read") }}</AppButton>
    </template>
    <p v-if="state.reading" class="muted" role="status" data-disk="containers-reading">{{ t("disk.containers.reading") }}</p>
    <FailureReason v-if="state.error !== null" :error="failure.detail" :title="failure.coded ? t(failure.key, failure.params) : t('disk.containers.failed')" data-disk="containers-failed" />
    <template v-if="state.usage && state.readAt">
      <RecordTable scope="disk-usage" :name-label="t('disk.containers.columns.name')" :columns="columns" :rows="state.usage.kinds" :key-of="(row) => row.name" :name-of="titleOf" :selected="null" :has-more="false" @select="open">
        <template #cell="{ row, column }">
          <span v-if="column === 'size'">{{ row.size }}</span>
          <span v-else-if="column === 'reclaimable'">{{ row.reclaimable }}</span>
          <span v-else class="muted">{{ numberOf(column === "count" ? row.count : row.active) }}</span>
        </template>
      </RecordTable>
      <p class="muted">{{ t("disk.containers.when", { program: state.usage.program, time: format.time(state.readAt) }) }}</p>
      <p data-disk="containers-note">{{ t("disk.containers.note") }}</p>
    </template>
    <p v-else-if="!state.reading && state.error === null" class="muted">{{ t("disk.containers.invite") }}</p>
  </PanelBox>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }
}
</style>
