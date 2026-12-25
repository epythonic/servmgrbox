<!-- Таблица открытых портов: кто держит порт, на каких адресах и сколько соединений. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { holderText, isWide, portTitle, scopeText, type PortRow } from "./sockets";

defineProps<{ rows: readonly PortRow[]; sshPort: number | null; selected: string | null; hasMore: boolean }>();
const emit = defineEmits<{ select: [key: string]; more: [] }>();
const { t } = useI18n();
const format = useFormatters();
const table = useTemplateRef<HTMLElement>("table");

/** Возвращает выбранную строку на вид. */
function reveal(): void {
  table.value?.querySelector("tr.selected")?.scrollIntoView({ block: "nearest" });
}
// Сведения о порте укорачивают таблицу: выбранная внизу строка иначе ушла бы из вида.
const resizing = new ResizeObserver(reveal);
onMounted(() => { if (table.value) resizing.observe(table.value); });
onBeforeUnmount(() => { resizing.disconnect(); });

const columns = computed((): RecordColumn[] => [
  { key: "program", label: t("sockets.columns.program") },
  { key: "scope", label: t("sockets.columns.scope") },
  { key: "owner", label: t("sockets.columns.owner"), spare: 2 },
  { key: "connections", label: t("sockets.columns.connections"), spare: 1 },
]);
</script>

<template>
  <div ref="table" class="table">
    <RecordTable scope="sockets" :name-label="t('sockets.columns.port')" :columns="columns" :rows="rows" :key-of="(row) => row.key" :name-of="portTitle" :selected="selected" short-names :has-more="hasMore" @select="emit('select', $event)" @more="emit('more')">
      <template #name="{ row }">
        <span v-if="row.protocol === 'tcp' && row.port === sshPort" class="badge" :title="t('sockets.details.own')" data-sockets="own">{{ t("sockets.badge.own") }}</span>
        <span v-if="row.container" class="badge" data-sockets="container">{{ t("sockets.badge.container") }}</span>
      </template>
      <template #cell="{ row, column }">
        <template v-if="column === 'program'">
          <span v-if="holderText(row)" class="clip" :title="holderText(row) ?? undefined">{{ holderText(row) }}</span>
          <span v-else-if="row.gap" class="clip muted" :title="t(`sockets.programGap.${row.gap}`)">{{ t(`sockets.programGap.${row.gap}`) }}</span>
        </template>
        <span v-else-if="column === 'scope'" class="clip" :class="{ muted: !isWide(row) }" :title="scopeText(row)">{{ scopeText(row) }}</span>
        <span v-else-if="column === 'owner'" class="muted">{{ row.owners.join(", ") }}</span>
        <span v-else :class="{ muted: !row.total.active }">{{ format.number(row.total.active) }}</span>
      </template>
    </RecordTable>
  </div>
</template>

<style scoped>
@layer components {
  .table {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  .badge {
    flex: none;
    padding: 1px 8px;
    border-radius: 10px;
    border: 1px solid var(--line);
    background: var(--panel);
    color: var(--text);
    font-size: 12px;
  }

  .muted {
    color: var(--muted);
  }

  /* В узкой таблице место отдано номеру порта; полный текст — в подсказке и в сведениях. */
  @container records-table (width < 600px) {
    .clip {
      display: block;
      max-width: 138px;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }
}
</style>
