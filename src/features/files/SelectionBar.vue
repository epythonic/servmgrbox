<!--
  Строка действий над выбранными записями. Действие, неприменимое к
  выбранному, не показывается: переименовать можно одну запись, открыть в
  редакторе — один текстовый файл в пределах размера редактора.
-->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { FolderEntry } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { canEdit } from "./entries";

const { entries } = defineProps<{
  /** Выбранные записи; строка показана, только когда они есть. */
  entries: readonly FolderEntry[];
}>();
const emit = defineEmits<{
  edit: [entry: FolderEntry];
  download: [];
  rename: [entry: FolderEntry];
  access: [];
  delete: [];
  clear: [];
}>();
const { t } = useI18n();
const format = useFormatters();

/** Единственная выбранная запись; `null`, если выбрано несколько. */
const one = computed(() => (entries.length === 1 ? entries[0] ?? null : null));
</script>

<template>
  <div class="selection" role="toolbar" :aria-label="t('files.selection.many', { count: format.number(entries.length) })" data-files="selection">
    <span class="count" data-files="selected">{{ one ? t("files.selection.one", { name: one.name }) : t("files.selection.many", { count: format.number(entries.length) }) }}</span>
    <AppButton v-if="one && canEdit(one)" icon="edit" data-files-action="edit" @click="emit('edit', one)">{{ t("files.selection.edit") }}</AppButton>
    <AppButton icon="download" data-files-action="download" @click="emit('download')">{{ t("files.selection.download") }}</AppButton>
    <AppButton v-if="one" data-files-action="rename" @click="emit('rename', one)">{{ t("files.selection.rename") }}</AppButton>
    <AppButton icon="shield" data-files-action="access" @click="emit('access')">{{ t("files.selection.access") }}</AppButton>
    <AppButton icon="trash" class="danger" data-files-action="delete" @click="emit('delete')">{{ t("files.selection.delete") }}</AppButton>
    <AppButton variant="quiet" data-files-action="clear" @click="emit('clear')">{{ t("files.selection.clear") }}</AppButton>
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
  }

  .count {
    flex: 1 1 160px;
    min-width: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .danger {
    color: var(--err);
  }
}
</style>
