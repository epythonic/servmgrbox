<!-- Какой список показать и поиск в нём. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { packageTabs, type PackageTab } from "./packages";

const { query } = defineProps<{
  tab: PackageTab;
  query: string;
  /** Сколько обновлений: число стоит на кнопке списка. */
  upgrades: number;
}>();
const emit = defineEmits<{ tab: [tab: PackageTab]; search: [query: string] }>();
const { t } = useI18n();
const format = useFormatters();
const typed = computed({ get: () => query, set: (value) => { emit("search", value); } });
</script>

<template>
  <div class="toolbar">
    <div class="tabs" role="group" :aria-label="t('packages.tabs.label')">
      <AppButton v-for="item in packageTabs" :key="item" :pressed="tab === item" :data-packages-tab="item" @click="emit('tab', item)">
        {{ t(`packages.tabs.${item}`) }}<span v-if="item === 'upgrades' && upgrades" class="count">{{ format.number(upgrades) }}</span>
      </AppButton>
    </div>
    <SearchField v-model="typed" :label="t(`packages.search.${tab}`)" data-packages="search" />
  </div>
</template>

<style scoped>
@layer components {
  .toolbar,
  .tabs {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .toolbar {
    flex: none;
    gap: 8px 16px;
  }

  .count {
    padding: 0 6px;
    border-radius: 10px;
    background: var(--sel);
    font-size: 12px;
  }
}
</style>
