<!-- Службы проекта: состояние всех копий, образ и что с ними сделает применение файлов. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { Container } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { inTrouble, isAlive, stateText } from "@/shared/lib/container-state";
import RecordTable from "@/shared/ui/RecordTable.vue";
import type { ProjectState, ServiceRow } from "./projects";
import StateMark from "./StateMark.vue";

defineProps<{
  services: readonly ServiceRow[];
  selected: string | null;
}>();
const emit = defineEmits<{ select: [name: string] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed(() => [
  { key: "state", label: t("compose.columns.state") },
  { key: "image", label: t("compose.columns.image"), spare: 2 },
  { key: "change", label: t("compose.columns.change"), spare: 1 },
] as const);

/** Копия, по которой судят о службе: неисправная важнее остановленной, а та — работающей. */
function telling({ containers }: ServiceRow): Container | undefined {
  return containers.find(inTrouble) ?? containers.find((item) => !isAlive(item)) ?? containers[0];
}

/** Состояние службы для цвета. */
function toneOf(service: ServiceRow): ProjectState {
  const copy = telling(service);
  if (!copy) return "absent";
  if (inTrouble(copy)) return "trouble";
  if (copy.state === "paused") return "partial";
  if (isAlive(copy)) return "running";
  return service.containers.some(isAlive) ? "partial" : "stopped";
}

/** Состояние службы словами: у нескольких копий — сколько работает и что с той, которой плохо. */
function textOf(service: ServiceRow): string {
  const copy = telling(service);
  if (!copy) return t("compose.state.missing");
  const { length } = service.containers;
  const alive = service.containers.filter(isAlive).length;
  const parts = length === 1 ? [stateText(copy)] : [
    t("compose.working", { alive: format.number(alive), total: format.number(length) }),
    ...(alive === length && !inTrouble(copy) ? [] : [stateText(copy)]),
  ];
  return [...parts, ...(copy.health && copy.health !== "healthy" ? [t(`containers.health.${copy.health}`)] : [])].join(" · ");
}

/** Образ: из файлов, а если они не прочитаны — тот, на котором служба работает. */
function imageOf(service: ServiceRow): string {
  return service.definition?.image ?? service.containers[0]?.image ?? (service.definition?.built ? t("compose.service.built") : "");
}
</script>

<template>
  <RecordTable scope="compose-service" :name-label="t('compose.columns.service')" :columns="columns" :rows="services" :key-of="(row) => row.name" :name-of="(row) => row.name" :selected="selected" :has-more="false" @select="emit('select', $event)">
    <template #cell="{ row, column }">
      <StateMark v-if="column === 'state'" :tone="toneOf(row)" :text="textOf(row)" />
      <span v-else-if="column === 'image'" class="muted" :title="imageOf(row)">{{ imageOf(row) }}</span>
      <span v-else-if="row.change" :class="['muted', { attention: row.change === 'recreated' || row.change === 'reduced' }]" :title="t(`compose.change.${row.change}`)">{{ t(`compose.change.${row.change}`) }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .attention {
    color: var(--warn);
  }
}
</style>
