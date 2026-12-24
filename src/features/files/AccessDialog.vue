<!--
  Окно «Права и владелец» для выбранных записей. Поля заполнены нынешними
  значениями, а где у записей они разные — пусты; пустое поле означает «не
  менять». Отправляется только то, что пользователь изменил. Пока окно
  открыто, навигация запрещена.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { FolderEntry } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { isOwnerName, modeOctal, modeSymbols, parseMode } from "@/shared/lib/file-mode";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { changeAccess, failureLines } from "./actions";
import { sharedValue } from "./entries";

const { serverId, entries } = defineProps<{
  /** Сервер, на котором окно открыли: действие относится к нему. */
  serverId: string;
  /** Записи, выбранные в момент открытия окна. */
  entries: readonly FolderEntry[];
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const format = useFormatters();

/** Нынешние значения: то, что стоит в полях при открытии. */
const initial = {
  mode: ((mode) => (mode === null ? "" : modeOctal(mode)))(sharedValue(entries, (entry) => entry.mode)),
  owner: sharedValue(entries, (entry) => entry.owner ?? entry.uid?.toString() ?? null) ?? "",
  group: sharedValue(entries, (entry) => entry.group ?? entry.gid?.toString() ?? null) ?? "",
};
const mode = ref(initial.mode);
const owner = ref(initial.owner);
const group = ref(initial.group);
const working = ref(false);
const problem = ref<readonly string[]>([]);

const parsedMode = computed(() => parseMode(mode.value));
const hasLinks = computed(() => entries.some((entry) => entry.kind === "symlink"));
/** Что уйдёт на сервер: только изменённые поля, остальные пусты. */
const change = computed(() => ({
  mode: mode.value.trim() === initial.mode ? "" : mode.value.trim(),
  owner: owner.value === initial.owner ? "" : owner.value,
  group: group.value === initial.group ? "" : group.value,
}));
const nothing = computed(() => !change.value.mode && !change.value.owner && !change.value.group);

let release: (() => void) | undefined;
onMounted(() => { release = holdNavigation(); });
onBeforeUnmount(() => { release?.(); });

/** Закрывает окно, если действие не идёт. */
function close(): void {
  if (!working.value) emit("close");
}

/** Проверяет набранное и меняет права и владельца. */
async function submit(): Promise<void> {
  if (working.value || nothing.value) return;
  if (parsedMode.value === undefined) {
    problem.value = [t("files.failure.invalidMode")];
    return;
  }
  if (!isOwnerName(owner.value) || !isOwnerName(group.value)) {
    problem.value = [t("files.failure.invalidOwner")];
    return;
  }
  working.value = true;
  problem.value = [];
  try {
    await changeAccess(serverId, entries, change.value);
    working.value = false;
    emit("close");
  } catch (error) {
    working.value = false;
    if (!(error instanceof OperationCancelledError)) problem.value = failureLines(error);
  }
}
</script>

<template>
  <ModalDialog v-if="!working" :label="t('files.access.title')" data-files="access-dialog" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("files.access.title") }}</h2>
      <p class="subject">{{ entries.length === 1 ? t("files.access.one", { name: entries[0]?.name }) : t("files.access.many", { count: format.number(entries.length) }) }}</p>
      <label class="field">
        <span>{{ t("files.access.mode") }}</span>
        <input v-model="mode" type="text" inputmode="numeric" autocomplete="off" spellcheck="false" :readonly="working" data-files="access-mode" />
        <small v-if="typeof parsedMode === 'number'" data-files="access-symbols">{{ t("files.access.modeNow", { symbols: modeSymbols(parsedMode) }) }}</small>
      </label>
      <div class="pair">
        <label class="field">
          <span>{{ t("files.access.owner") }}</span>
          <input v-model="owner" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" :readonly="working" data-files="access-owner" />
        </label>
        <label class="field">
          <span>{{ t("files.access.group") }}</span>
          <input v-model="group" type="text" autocomplete="off" autocapitalize="off" spellcheck="false" :readonly="working" data-files="access-group" />
        </label>
      </div>
      <p class="note">{{ t("files.access.keep") }} {{ t("files.access.root") }}</p>
      <p v-if="hasLinks" class="note" data-files="access-links">{{ t("files.access.links") }}</p>
      <div v-if="problem.length" class="problem" role="alert" data-files="access-problem">
        <p v-for="line in problem" :key="line">{{ line }}</p>
      </div>
      <div class="actions">
        <AppButton :disabled="working" data-files="access-cancel" @click="close">{{ t("files.access.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="working || nothing" :title="nothing ? t('files.access.nothing') : undefined" data-files="access-submit">
          {{ working ? t("files.name.working") : t("files.access.apply") }}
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
  }

  .subject {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;

    & input {
      min-height: 32px;
      padding: 0 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);
    }

    & small {
      color: var(--muted);
      font-family: var(--mono);
      font-size: 13px;
    }
  }

  .note {
    color: var(--muted);
    font-size: 13px;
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
