<!-- Контейнеры таблицей: состояние словами, образ, нагрузка и порты. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Container, ContainerLoad } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { stateText } from "./actions";
import { inTrouble, isAlive, keyOf, loadOf } from "./containers";
import RecordTable from "./RecordTable.vue";

const { load, readAt } = defineProps<{
  containers: readonly Container[];
  load: readonly ContainerLoad[];
  /** Когда список прочитан: от этого времени считается, сколько контейнер работает. */
  readAt: number;
  selected: string | null;
  hasMore: boolean;
}>();
const emit = defineEmits<{ select: [id: string]; details: [id: string]; more: [] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed(() => [
  { key: "state", label: t("containers.columns.state") },
  { key: "image", label: t("containers.columns.image"), spare: 2 },
  { key: "load", label: t("containers.columns.load"), spare: 1 },
  { key: "ports", label: t("containers.columns.ports"), spare: 3 },
] as const);

/** Сколько контейнер работает; часы сервера могут спешить, поэтому не меньше нуля. */
function uptime(container: Container): string | null {
  if (container.state !== "running" || container.startedAt === null) return null;
  return format.duration(Math.max(0, readAt / 1000 - container.startedAt));
}

/** Нагрузка словами; у неработающего контейнера её не бывает. */
function loadText(container: Container): string {
  if (!isAlive(container)) return "";
  const measured = loadOf(container, load);
  if (!measured || (measured.cpuPercent === null && measured.memoryUsageBytes === null)) return t("containers.noData");
  const cpu = measured.cpuPercent === null ? t("containers.noData") : format.percent(measured.cpuPercent, 1);
  const memory = measured.memoryUsageBytes === null ? t("containers.noData") : format.bytes(measured.memoryUsageBytes);
  return `${cpu} · ${memory}`;
}
</script>

<template>
  <RecordTable :columns="columns" :rows="containers" :key-of="keyOf.containers" :name-of="(item) => item.name" :selected="selected" :has-more="hasMore" @select="emit('select', $event)" @details="emit('details', $event)" @more="emit('more')">
    <template #name="{ row }">
      <span v-if="row.project" class="project" :title="t('containers.project', { name: row.project })" data-containers="project">{{ row.project }}</span>
    </template>
    <template #cell="{ row, column }">
      <template v-if="column === 'state'">
        <span :class="['state', row.state, { trouble: inTrouble(row) }]"><span class="dot" aria-hidden="true" />{{ stateText(row) }}</span>
        <span v-if="row.health && row.health !== 'healthy'" :class="['sub', { trouble: row.health === 'unhealthy' }]" data-containers="health">{{ t(`containers.health.${row.health}`) }}</span>
        <span v-if="uptime(row)" class="sub">{{ uptime(row) }}</span>
      </template>
      <span v-else-if="column === 'image'" class="muted" :title="row.image">{{ row.image }}</span>
      <span v-else-if="column === 'load'" class="muted number">{{ loadText(row) }}</span>
      <span v-else class="muted" :title="row.ports.join('\n')">{{ row.ports.join(", ") }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .project {
    flex: 0 2 auto;
    min-width: 0;
    padding: 1px 7px;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: 10px;
    color: var(--muted);
    font-size: 12px;
    text-overflow: ellipsis;
  }

  .state {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);

    &.running {
      color: var(--acc);
    }

    &:is(.paused, .removing) {
      color: var(--warn);
    }

    &.trouble:not(.running) {
      color: var(--err);
      font-weight: 600;
    }
  }

  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: currentColor;
  }

  .sub {
    margin-inline-start: 8px;
    color: var(--muted);
    font-size: 13px;

    &.trouble {
      color: var(--err);
      font-weight: 600;
    }
  }

  .muted {
    color: var(--muted);
  }

  .number {
    font-variant-numeric: tabular-nums;
  }
}
</style>
