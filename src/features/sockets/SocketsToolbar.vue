<!-- Какой список показать, отбор портов и поиск. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import AppButton from "@/shared/ui/AppButton.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { socketTabs, type SocketTab } from "./sockets";

const { query } = defineProps<{ tab: SocketTab; query: string; wideOnly: boolean }>();
const emit = defineEmits<{ tab: [tab: SocketTab]; wideOnly: [wideOnly: boolean]; search: [query: string] }>();
const { t } = useI18n();
const typed = computed({ get: () => query, set: (value) => { emit("search", value); } });
</script>

<template>
  <div class="toolbar">
    <div class="group" role="group" :aria-label="t('sockets.tabs.label')">
      <AppButton v-for="item in socketTabs" :key="item" :pressed="tab === item" :data-sockets-tab="item" @click="emit('tab', item)">{{ t(`sockets.tabs.${item}`) }}</AppButton>
    </div>
    <AppButton v-if="tab === 'ports'" :pressed="wideOnly" data-sockets="wide-only" @click="emit('wideOnly', !wideOnly)">{{ t("sockets.wideOnly") }}</AppButton>
    <SearchField v-model="typed" :label="t(`sockets.search.${tab}`)" data-sockets="search" />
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
}
</style>
