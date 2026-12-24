<!--
  Таблица правил в порядке файрвола. Имя строки — порт или служба; правило,
  которое приложение не разобрало, показано так, как его печатает файрвол.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FirewallRule } from "@/shared/api/models";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { actionText, protocolText, sourceText, targetText } from "./rules";

defineProps<{ rules: readonly FirewallRule[]; selected: string | null }>();
const emit = defineEmits<{ select: [id: string] }>();
const { t } = useI18n();

const columns = computed((): RecordColumn[] => [
  { key: "action", label: t("firewall.columns.action") },
  { key: "source", label: t("firewall.columns.source") },
  { key: "protocol", label: t("firewall.columns.protocol"), spare: 1 },
  { key: "direction", label: t("firewall.columns.direction"), spare: 2 },
]);

/** Цвет действия: запрет и разрешение различаются с первого взгляда. */
function toneOf({ action }: FirewallRule): string {
  return action === "allow" || action === "limit" ? "good" : action === "other" ? "muted" : "bad";
}
</script>

<template>
  <RecordTable scope="firewall" :name-label="t('firewall.columns.target')" :columns="columns" :rows="rules" :key-of="(rule) => rule.id" :name-of="targetText" :selected="selected" :has-more="false" @select="emit('select', $event)">
    <template #name="{ row }">
      <span v-if="row.opensSsh" class="badge" data-firewall="ssh-badge">{{ t("firewall.rule.ssh") }}</span>
      <span v-if="row.scope !== 'both'" class="badge warn" data-firewall="scope">{{ t(`firewall.rule.scope.${row.scope}`) }}</span>
    </template>
    <template #cell="{ row, column }">
      <span v-if="column === 'action'" :class="toneOf(row)">{{ actionText(row) }}</span>
      <span v-else-if="column === 'source'" :title="sourceText(row)">{{ sourceText(row) }}</span>
      <span v-else-if="column === 'protocol'" class="muted">{{ protocolText(row) }}</span>
      <span v-else class="muted">{{ t(`firewall.rule.direction.${row.direction}`) }}</span>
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

  .bad {
    color: var(--err);
  }

  .muted {
    color: var(--muted);
  }
}
</style>
