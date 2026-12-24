<!--
  Окно с одним полем имени: новая папка, новый пустой файл или новое имя
  записи. Отказ сервера (имя занято, нет прав) показан в окне, и окно остаётся
  открытым с набранным именем. Пока окно открыто, навигация запрещена.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { FolderEntry } from "@/shared/api/models";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { isEntryName } from "@/shared/lib/remote-path";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { createEntry, failureLines, renameEntry } from "./actions";

/** Что делает окно. */
export type NameTask =
  | { kind: "folder" | "file"; folder: string }
  | { kind: "rename"; entry: FolderEntry };

const { serverId, task } = defineProps<{
  /** Сервер, на котором окно открыли: действие относится к нему. */
  serverId: string;
  task: NameTask;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const name = ref(task.kind === "rename" ? task.entry.name : "");
const working = ref(false);
/** Абзацы объяснения отказа; пусто, если его нет. */
const problem = ref<readonly string[]>([]);
const field = useTemplateRef("field");
const title = computed(() => {
  if (task.kind === "rename") return t("files.name.renameTitle", { name: task.entry.name });
  return t(task.kind === "folder" ? "files.name.folderTitle" : "files.name.fileTitle");
});
const unchanged = computed(() => task.kind === "rename" && name.value === task.entry.name);

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation();
  field.value?.focus();
  // У переименования выделено имя без расширения: чаще всего меняют его.
  if (task.kind === "rename") field.value?.setSelectionRange(0, name.value.lastIndexOf(".") > 0 ? name.value.lastIndexOf(".") : name.value.length);
});
onBeforeUnmount(() => { release?.(); });

/** Закрывает окно, если действие не идёт: иначе его итог некому было бы показать. */
function close(): void {
  if (!working.value) emit("close");
}

/** Выполняет действие. Имя уходит как набрано: пробел на краю — часть имени. */
async function submit(): Promise<void> {
  if (working.value || unchanged.value) return;
  if (!isEntryName(name.value)) {
    problem.value = [t("files.failure.invalidName")];
    return;
  }
  working.value = true;
  problem.value = [];
  try {
    if (task.kind === "rename") await renameEntry(serverId, task.entry, name.value);
    else await createEntry(serverId, task.folder, name.value, task.kind);
    working.value = false;
    emit("close");
  } catch (error) {
    working.value = false;
    // Отменённое в списке операций действие на сервере ничего не изменило.
    if (!(error instanceof OperationCancelledError)) problem.value = failureLines(error);
  }
}
</script>

<template>
  <ModalDialog v-if="!working" :label="title" data-files="name-dialog" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ title }}</h2>
      <p v-if="task.kind !== 'rename'" class="where">{{ t("files.name.where", { path: task.folder }) }}</p>
      <label class="field">
        <span>{{ t("files.name.label") }}</span>
        <input ref="field" v-model="name" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" :readonly="working" data-files="name-input" />
      </label>
      <div v-if="problem.length" class="problem" role="alert" data-files="name-problem">
        <p v-for="line in problem" :key="line">{{ line }}</p>
      </div>
      <div class="actions">
        <AppButton :disabled="working" data-files="name-cancel" @click="close">{{ t("files.name.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="working || name === '' || unchanged" data-files="name-submit">
          {{ working ? t("files.name.working") : t(task.kind === "rename" ? "files.name.rename" : "files.name.create") }}
        </AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .where {
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & input {
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);
    }
  }

  .problem {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 10px 12px;
    border-radius: 6px;
    background: var(--err-soft);
    color: var(--err);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
