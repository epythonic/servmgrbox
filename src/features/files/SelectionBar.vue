<!--
  Строка действий над выбранными записями. Действие, неприменимое к
  выбранному, не показывается: переименовать можно одну запись, открыть в
  редакторе — один текстовый файл в пределах размера редактора.

  Строка всегда в одну линию и одной высоты: в узком окне подписи кнопок
  уходят в подсказки. Иначе, появившись, она отняла бы место у таблицы, и
  второй щелчок двойного попал бы уже не в ту запись.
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
    <span class="count" :title="one?.name" data-files="selected">{{ one ? t("files.selection.one", { name: one.name }) : t("files.selection.many", { count: format.number(entries.length) }) }}</span>
    <AppButton v-if="one && canEdit(one)" icon="edit" :title="t('files.selection.edit')" :aria-label="t('files.selection.edit')" data-files-action="edit" @click="emit('edit', one)">
      <span class="text">{{ t("files.selection.edit") }}</span>
    </AppButton>
    <AppButton icon="download" :title="t('files.selection.download')" :aria-label="t('files.selection.download')" data-files-action="download" @click="emit('download')">
      <span class="text">{{ t("files.selection.download") }}</span>
    </AppButton>
    <AppButton v-if="one" data-files-action="rename" @click="emit('rename', one)">{{ t("files.selection.rename") }}</AppButton>
    <AppButton icon="shield" :title="t('files.selection.access')" :aria-label="t('files.selection.access')" data-files-action="access" @click="emit('access')">
      <span class="text">{{ t("files.selection.access") }}</span>
    </AppButton>
    <AppButton icon="trash" class="danger" :title="t('files.selection.delete')" :aria-label="t('files.selection.delete')" data-files-action="delete" @click="emit('delete')">
      <span class="text">{{ t("files.selection.delete") }}</span>
    </AppButton>
    <AppButton variant="quiet" icon="close" :label="t('files.selection.clear')" data-files-action="clear" @click="emit('clear')" />
  </div>
</template>

<style scoped>
@layer components {
  .selection {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 8px;
    min-width: 0;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--sel);
  }

  .count {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: pre;
  }

  .danger {
    color: var(--err);
  }

  /* Порог — ширина, на которой русские подписи ещё помещаются в одну линию. */
  @container files-under (width < 960px) {
    .text {
      display: none;
    }
  }
}
</style>
