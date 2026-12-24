<!-- Поиск контейнеров и отбор по состоянию со счётчиками всех контейнеров сервера. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { containerFilters, type ContainerFilter } from "./containers";

const { query, filter, counts } = defineProps<{
  query: string;
  filter: ContainerFilter;
  /** Сколько контейнеров подходит под каждый отбор без учёта поиска. */
  counts: Record<ContainerFilter, number>;
}>();
const emit = defineEmits<{ search: [query: string]; filter: [filter: ContainerFilter] }>();
const { t } = useI18n();
const format = useFormatters();
const typed = computed({ get: () => query, set: (value) => { emit("search", value); } });
</script>

<template>
  <div class="toolbar">
    <SearchField v-model="typed" :label="t('containers.toolbar.search')" data-containers="search" />
    <div class="filters" role="group" :aria-label="t('containers.toolbar.filter')">
      <AppButton v-for="kind in containerFilters" :key="kind" :pressed="filter === kind" :data-containers-filter="kind" @click="emit('filter', kind)">
        <span>{{ t(`containers.toolbar.${kind}`) }}</span>
        <span :class="['number', { alarm: kind === 'trouble' && counts.trouble > 0 }]">{{ format.number(counts[kind]) }}</span>
      </AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .toolbar,
  .filters {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .number {
    color: var(--muted);
    font-variant-numeric: tabular-nums;

    &.alarm {
      color: var(--err);
      font-weight: 600;
    }
  }
}
</style>
