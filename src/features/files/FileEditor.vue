<!--
  Редактор файла поверх экрана «Файлы». Это панель внутри экрана, а не
  системное окно: строка операций остаётся доступной, и сохранение можно
  отменить. Пока редактор открыт, навигация запрещена; закрытие с
  несохранённым текстом спрашивает подтверждение.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { useFormatters } from "@/shared/i18n/format";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import { useEditor, type EditorState } from "./editor";

const { serverId, state } = defineProps<{
  /** Сервер, на котором открыт файл. */
  serverId: string;
  state: EditorState;
}>();
const { t } = useI18n();
const format = useFormatters();
const editor = useEditor();
const field = useTemplateRef("field");

/** Идёт перечитывание версии сервера: до ответа текст не меняют, иначе ответ заменил бы набранное. */
const reloading = computed(() => editor.openingOf(serverId) !== null);
const dirty = computed(() => state.content !== state.savedContent);
/** Размер файла, каким он будет записан: CRLF занимает два байта. */
const size = computed(() => {
  const bytes = new Blob([state.content]).size;
  return state.lineEnding === "crlf" ? bytes + (state.content.match(/\n/g)?.length ?? 0) : bytes;
});
const deleted = computed(() => state.conflict?.current === null);

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => editor.isDirty(serverId));
  field.value?.focus();
});
onBeforeUnmount(() => { release?.(); });

/** Ctrl+S и Cmd+S сохраняют, Escape закрывает редактор. */
function onKeydown(event: KeyboardEvent): void {
  if ((event.ctrlKey || event.metaKey) && !event.altKey && event.code === "KeyS") {
    event.preventDefault();
    if (dirty.value) void editor.save(serverId);
  } else if (event.key === "Escape") {
    event.preventDefault();
    void editor.close(serverId);
  }
}
</script>

<template>
  <section class="editor" :aria-label="t('files.editor.title')" data-files="editor" @keydown="onKeydown">
    <header>
      <div class="titles">
        <h2>{{ t("files.editor.title") }}</h2>
        <p class="path" data-files="editor-path">{{ state.path }}</p>
      </div>
      <AppButton variant="quiet" icon="close" :label="t('files.editor.close')" :disabled="state.saving" data-files="editor-close" @click="editor.close(serverId)" />
    </header>

    <div v-if="state.conflict" class="conflict" role="alert" data-files="editor-conflict">
      <p>{{ t(deleted ? "files.editor.conflict.deleted" : "files.editor.conflict.changed") }}</p>
      <div class="choices">
        <AppButton v-if="!deleted" :disabled="state.saving" data-files="editor-reload" @click="editor.reload(serverId)">{{ t("files.editor.conflict.reload") }}</AppButton>
        <AppButton class="danger" :disabled="state.saving" data-files="editor-overwrite" @click="editor.overwrite(serverId)">{{ t(deleted ? "files.editor.conflict.recreate" : "files.editor.conflict.overwrite") }}</AppButton>
      </div>
    </div>
    <div v-if="state.notice.length" class="notice" role="alert" data-files="editor-notice">
      <p v-for="line in state.notice" :key="line">{{ line }}</p>
    </div>

    <textarea
      ref="field"
      class="text"
      :value="state.content"
      :readonly="state.saving || reloading"
      :aria-label="t('files.editor.text', { path: state.path })"
      spellcheck="false"
      autocapitalize="off"
      autocomplete="off"
      wrap="off"
      data-files="editor-text"
      @input="editor.type(serverId, field?.value ?? state.content)"
    />

    <footer>
      <span class="status" data-files="editor-status">
        {{ t(dirty ? "files.editor.changed" : "files.editor.saved") }} · {{ state.lineEnding === "crlf" ? "CRLF" : "LF" }} · {{ format.bytes(size) }}
      </span>
      <AppButton variant="primary" :disabled="!dirty || state.saving" data-files="editor-save" @click="editor.save(serverId)">
        {{ state.saving ? t("files.editor.saving") : t("files.editor.save") }}
      </AppButton>
    </footer>
  </section>
</template>

<style scoped>
@layer components {
  .editor {
    position: absolute;
    inset: 0;
    z-index: 2;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    background: var(--bg);
  }

  header,
  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .titles {
    min-width: 0;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  .path {
    color: var(--muted);
    font-family: var(--mono);
    font-size: 13px;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .conflict,
  .notice {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .danger {
    color: var(--err);
  }

  .text {
    flex: 1;
    min-height: 120px;
    margin: 0;
    padding: 12px;
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    background: var(--panel);
    color: var(--text);
    font: 13px/1.5 var(--mono);
    resize: none;
    tab-size: 4;

    &:focus-visible {
      outline: 2px solid var(--acc);
      outline-offset: -2px;
    }
  }

  .status {
    color: var(--muted);
    font-size: 13px;
  }
}
</style>
