<!--
  Таблица ключей в порядке файла. Имя строки — комментарий: по нему ключ
  узнают; без комментария показан отпечаток. Ключ, который не пустит,
  отличается цветом и названной причиной.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AuthorizedKey, KeyObstacle, SshdSettings } from "@/shared/api/models";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { keyName, kindText, verdictWords } from "./keys";

const { obstacle, settings } = defineProps<{
  keys: readonly AuthorizedKey[];
  /** Помеха для всех ключей: с ней не пустит и годный. */
  obstacle: KeyObstacle | null;
  /** Настройки sshd; `null`, если они неизвестны. */
  settings: SshdSettings | null;
  selected: string | null;
}>();
const emit = defineEmits<{ select: [id: string] }>();
const { t } = useI18n();

const columns = computed((): RecordColumn[] => [
  { key: "verdict", label: t("keys.columns.verdict") },
  { key: "kind", label: t("keys.columns.kind"), spare: 2 },
  { key: "fingerprint", label: t("keys.columns.fingerprint"), spare: 3 },
]);
</script>

<template>
  <RecordTable scope="keys" :name-label="t('keys.columns.comment')" :columns="columns" :rows="keys" :key-of="(key) => key.id" :name-of="keyName" :selected="selected" :has-more="false" @select="emit('select', $event)">
    <template #name="{ row }">
      <span v-if="row.own === 'yes'" class="own" data-keys="own">{{ t("keys.own") }}</span>
    </template>
    <template #cell="{ row, column }">
      <span v-if="column === 'verdict'" :class="verdictWords(row, obstacle, settings).tone">{{ verdictWords(row, obstacle, settings).text }}</span>
      <span v-else-if="column === 'kind'" class="muted" :title="row.kind">{{ kindText(row) }}</span>
      <code v-else class="print" :title="row.fingerprint">{{ row.fingerprint }}</code>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .own {
    flex: none;
    margin-inline-start: 8px;
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--sel);
    color: var(--text);
    font-size: 12px;
  }

  .bad {
    color: var(--err);
  }

  .muted {
    color: var(--muted);
  }

  .print {
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
  }
}
</style>
