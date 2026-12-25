<!-- Таблица групп с участниками: и записанными в группе, и теми, для кого она основная. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountGroup } from "@/shared/api/models";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { membersOf, powerOf } from "./accounts";

defineProps<{ groups: readonly AccountGroup[]; selected: string | null }>();
const emit = defineEmits<{ select: [name: string] }>();
const { t } = useI18n();
const columns = computed((): RecordColumn[] => [
  { key: "gid", label: t("accounts.columns.gid") },
  { key: "members", label: t("accounts.columns.members") },
]);
</script>

<template>
  <RecordTable scope="users" :name-label="t('accounts.columns.group')" :columns="columns" :rows="groups" :key-of="(group) => group.name" :name-of="(group) => group.name" :selected="selected" :has-more="false" @select="emit('select', $event)">
    <template #name="{ row }">
      <span v-if="powerOf([row.name]).length" class="badge warn" data-users="power-badge">{{ t("accounts.badge.power") }}</span>
      <span v-if="!row.local" class="badge">{{ t("accounts.badge.networkGroup") }}</span>
    </template>
    <template #cell="{ row, column }">
      <span v-if="column === 'gid'" class="muted">{{ row.gid }}</span>
      <span v-else :title="membersOf(row).join(', ')">{{ membersOf(row).join(", ") || "—" }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .badge {
    flex: none;
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--sel);
    color: var(--text);
    font-size: 12px;

    &.warn {
      background: var(--warn-soft);
      color: var(--warn);
    }
  }

  .muted {
    color: var(--muted);
  }
}
</style>
