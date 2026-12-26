<!-- Таблица туннелей: имя, откуда и куда ведёт, можно ли пользоваться, сколько соединений. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { TunnelConfig } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { useTunnels } from "./store";
import { routeOf } from "./tunnels";

const { tunnels } = defineProps<{ tunnels: readonly TunnelConfig[]; selected: string | null }>();
const emit = defineEmits<{ select: [id: string]; edit: [tunnel: TunnelConfig] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useTunnels();

const columns = computed((): RecordColumn[] => [
  { key: "state", label: t("tunnels.columns.state") },
  { key: "route", label: t("tunnels.columns.route") },
  { key: "kind", label: t("tunnels.columns.kind"), spare: 2 },
  { key: "connections", label: t("tunnels.columns.connections"), spare: 1 },
]);

/** Сколько соединений открыто; у туннеля, который не работает, числа нет. */
function connectionsOf({ id }: TunnelConfig): string {
  const state = store.tunnelState(id);
  return state.status === "running" ? format.number(state.connections) : "";
}

/** Просит открыть форму туннеля. */
function edit(id: string): void {
  const tunnel = tunnels.find((item) => item.id === id);
  if (tunnel) emit("edit", tunnel);
}
</script>

<template>
  <RecordTable scope="tunnels" :name-label="t('tunnels.columns.name')" :columns="columns" :rows="tunnels" :key-of="(row) => row.id" :name-of="(row) => row.name" :selected="selected" :has-more="false" @select="emit('select', $event)" @details="edit">
    <template #cell="{ row, column }">
      <span v-if="column === 'state'" :class="['state', store.tunnelState(row.id).status]">{{ t(`tunnels.states.${store.tunnelState(row.id).status}`) }}</span>
      <span v-else-if="column === 'route'" class="route" :title="routeOf(row)">{{ routeOf(row) }}</span>
      <span v-else-if="column === 'kind'" class="muted">{{ t(`tunnels.kinds.${row.kind}.name`) }}</span>
      <template v-else>{{ connectionsOf(row) }}</template>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  /* Состояние названо словом; цвет только помогает его найти. */
  .state {
    color: var(--muted);

    &.running {
      color: var(--acc);
    }

    &.starting,
    &.reconnecting {
      color: var(--warn);
    }

    &.failed {
      color: var(--err);
    }
  }

  .route {
    font-family: var(--mono);
  }

  .muted {
    color: var(--muted);
  }
}
</style>
