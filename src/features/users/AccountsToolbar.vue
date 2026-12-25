<!-- Что показать: пользователей или группы, поиск и отбор. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { accountFilters, type AccountFilter, type AccountTab } from "./accounts";

const { query } = defineProps<{ tab: AccountTab; query: string; filter: AccountFilter }>();
const emit = defineEmits<{ tab: [tab: AccountTab]; search: [query: string]; filter: [filter: AccountFilter] }>();
const { t } = useI18n();
const tabs: readonly AccountTab[] = ["users", "groups"];
const typed = computed({ get: () => query, set: (value) => { emit("search", value); } });
</script>

<template>
  <div class="toolbar">
    <div class="choices" role="group" :aria-label="t('accounts.tabs.label')">
      <AppButton v-for="item in tabs" :key="item" :pressed="tab === item" :data-users-tab="item" @click="emit('tab', item)">{{ t(`accounts.tabs.${item}`) }}</AppButton>
    </div>
    <SearchField v-model="typed" :label="t(`accounts.search.${tab}`)" data-users="search" />
    <div class="choices" role="group" :aria-label="t('accounts.filter.label')">
      <AppButton v-for="item in accountFilters" :key="item" :pressed="filter === item" :data-users-filter="item" @click="emit('filter', item)">{{ t(`accounts.filter.${item}`) }}</AppButton>
    </div>
  </div>
</template>

<style scoped>
@layer components {
  .toolbar,
  .choices {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .toolbar {
    flex: none;
    gap: 8px 16px;
  }
}
</style>
