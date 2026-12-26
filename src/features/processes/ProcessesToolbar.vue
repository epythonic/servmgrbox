<!-- Поиск, порядок списка и потоки ядра. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { sortings, type Sorting } from "./processes";

const { query } = defineProps<{ query: string; sorting: Sorting; kernel: boolean; kernelCount: number }>();
const emit = defineEmits<{ show: [change: { query?: string; sorting?: Sorting; kernel?: boolean }] }>();
const { t } = useI18n();
const format = useFormatters();
const typed = computed({ get: () => query, set: (value) => { emit("show", { query: value }); } });
</script>

<template>
  <div class="toolbar">
    <SearchField v-model="typed" :label="t('processes.search')" data-processes="search" />
    <div class="group" role="group" :aria-label="t('processes.sorting.label')">
      <span class="muted">{{ t("processes.sorting.label") }}</span>
      <AppButton v-for="item in sortings" :key="item" :pressed="sorting === item" :data-processes-sorting="item" @click="emit('show', { sorting: item })">{{ t(`processes.sorting.${item}`) }}</AppButton>
    </div>
    <AppButton v-if="kernelCount" :pressed="kernel" data-processes="kernel" @click="emit('show', { kernel: !kernel })">{{ t("processes.kernel", { count: format.number(kernelCount) }) }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .toolbar,
  .group {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .toolbar {
    flex: none;
    gap: 8px 16px;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
