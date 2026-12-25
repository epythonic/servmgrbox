<!--
  Форма команды. Поля проверяет бэкенд при сохранении и называет то, которое
  надо исправить; введённое при отказе остаётся. Идущий запуск правка не меняет.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { CommandField, ServerProfile } from "@/shared/api/models";
import { isCommandFailure } from "@/shared/lib/command-failure";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { failureLines, save } from "./actions";
import { callsSudo, inputOf, type CommandDraft } from "./commands";

const { server, draft } = defineProps<{
  server: ServerProfile;
  /** Поля, с которыми форма открылась. */
  draft: CommandDraft;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();

const fields = reactive({ ...draft });
const form = useTemplateRef("form");
/** Отказ, который относится к полю, и отказ, который не относится ни к одному. */
const refused = shallowRef<{ field: CommandField; text: string } | null>(null);
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const dirty = computed(() => JSON.stringify(fields) !== JSON.stringify(draft));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value || saving.value);
  focus("name");
});
onBeforeUnmount(() => release?.());

/** Ставит курсор в поле. */
function focus(field: CommandField): void {
  form.value?.querySelector<HTMLElement>(`[data-commands-field="${field}"]`)?.focus();
}

/** Ошибка поля; пусто, если её нет. */
function errorOf(field: CommandField): string {
  return refused.value?.field === field ? refused.value.text : "";
}

/** Поле изменили: прежний отказ к нему уже не относится. */
function touched(field: CommandField): void {
  if (refused.value?.field === field) refused.value = null;
}

/** Закрывает форму; введённое без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("commands.confirm.closeTitle"), text: [t("commands.confirm.closeText")], confirmLabel: t("commands.confirm.close"), cancelLabel: t("commands.confirm.stay") });
  if (agreed) emit("close");
}

/** Сохраняет команду; отказ возвращает к полю, которое надо исправить. */
async function submit(): Promise<void> {
  if (saving.value) return;
  saving.value = true;
  refused.value = null;
  problem.value = [];
  try {
    await save(server.id, inputOf(server.id, fields));
    emit("close");
  } catch (error) {
    if (isCommandFailure(error) && error.field) {
      refused.value = { field: error.field, text: failureLines(error).join(" ") };
      const { field } = error;
      saving.value = false;
      await nextTick();
      focus(field);
    } else if (!(error instanceof OperationCancelledError)) problem.value = failureLines(error);
  }
  saving.value = false;
}
</script>

<template>
  <ModalDialog :label="t(draft.id ? 'commands.form.editTitle' : 'commands.form.newTitle')" data-commands="form" @close="close">
    <form ref="form" class="form" @submit.prevent="submit">
      <h2>{{ t(draft.id ? "commands.form.editTitle" : "commands.form.newTitle") }}</h2>
      <p v-if="draft.id && draft.everywhere" class="warn" data-commands="shared">{{ t("commands.form.shared") }}</p>

      <div class="field">
        <label for="command-name">{{ t("commands.form.name") }}</label>
        <input id="command-name" v-model="fields.name" :readonly="saving" :aria-invalid="errorOf('name') !== ''" aria-describedby="command-name-error" autocomplete="off" data-commands-field="name" @input="touched('name')" />
        <p id="command-name-error" class="error" role="status" data-commands-error="name">{{ errorOf("name") }}</p>
      </div>
      <div class="field">
        <label for="command-text">{{ t("commands.form.command") }}</label>
        <textarea id="command-text" v-model="fields.command" class="code" rows="6" :readonly="saving" :aria-invalid="errorOf('command') !== ''" aria-describedby="command-text-error command-text-note" autocapitalize="off" autocomplete="off" spellcheck="false" data-commands-field="command" @input="touched('command')" />
        <p id="command-text-error" class="error" role="status" data-commands-error="command">{{ errorOf("command") }}</p>
        <p id="command-text-note" class="muted">{{ t("commands.form.note") }}</p>
        <p v-if="!fields.asRoot && callsSudo(fields.command)" class="muted" role="status" data-commands="sudo-hint">{{ t("commands.form.sudo") }}</p>
      </div>

      <fieldset :disabled="saving">
        <label class="choice"><input v-model="fields.asRoot" type="checkbox" data-commands-field="asRoot" /><span>{{ t("commands.form.asRoot") }}</span></label>
        <label class="choice"><input v-model="fields.ask" type="checkbox" data-commands-field="ask" /><span>{{ t("commands.form.ask") }}</span></label>
        <label class="choice"><input v-model="fields.everywhere" type="checkbox" data-commands-field="everywhere" /><span>{{ t("commands.form.everywhere") }}</span></label>
      </fieldset>

      <div v-if="problem.length" class="problem" role="alert" data-commands="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>
      <div class="actions">
        <AppButton :disabled="saving" data-commands="cancel" @click="close">{{ t("commands.form.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="saving" data-commands="save">{{ t("commands.form.save") }}</AppButton>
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
    overflow: auto;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .choice {
    display: flex;
    align-items: baseline;
    gap: 8px;

    & input {
      accent-color: var(--acc);
    }
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & input,
    & textarea {
      width: 100%;
      min-height: 32px;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }

    & textarea {
      font-family: var(--mono);
      font-size: 13px;
      line-height: 1.5;
      resize: vertical;
    }
  }

  .error {
    color: var(--err);

    &:empty {
      display: none;
    }
  }

  .muted {
    color: var(--muted);
    font-size: 13px;
  }

  .warn {
    color: var(--warn);
  }

  .problem {
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
