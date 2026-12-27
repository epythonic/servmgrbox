<!--
  Форма сервера: новый, правка или копия. Набранное живёт, пока пользователь сам
  от него не откажется: отказ сохранить виден в самой форме, а вопросы ложатся
  поверх неё. Из карточки отклонённого входа форма открывается сразу на поле,
  которое исправляют.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import type { SavedSecrets, ServerField, ServerSaveResult, SshSources } from "@/shared/api/models";
import { readSshSources, savedSecrets, saveServer, serverChangeEffect } from "@/shared/api/servers";
import type { FailureWords } from "@/shared/lib/credential-failure";
import type { LoginCorrection } from "@/shared/lib/login-advice";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { describeServerError, isServerFailure } from "@/shared/lib/server-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { draftOf, fieldsOf, newFields, problemsOf, type ServerFields, type ServerIdentity } from "./server-form";
import ServerAboutFields from "./ServerAboutFields.vue";
import ServerAddressFields from "./ServerAddressFields.vue";
import ServerCardFields from "./ServerCardFields.vue";
import ServerImport from "./ServerImport.vue";
import ServerLoginFields from "./ServerLoginFields.vue";
import type { ServerFormRequest } from "./store";

const { request, leave } = defineProps<{
  request: ServerFormRequest;
  /** Спрашивает, можно ли закрыть соединения этих серверов. */
  leave: (serverIds: readonly string[]) => Promise<boolean>;
}>();
const emit = defineEmits<{ close: []; saved: [result: ServerSaveResult, created: boolean, connect: boolean] }>();
const { t } = useI18n();

const source = request.kind === "new" ? null : request.server;
const identity: ServerIdentity = request.kind === "edit"
  ? { id: request.server.id, isNew: false }
  : { id: crypto.randomUUID(), isNew: true, secretsFrom: source?.id };

const correction = request.kind === "new" ? undefined : request.correction;

/** Поля, с которыми форма открылась. Поле нового пароля, если просили его, сразу показано, но правкой ещё не считается. */
function initialFields(): ServerFields {
  if (!source) return newFields();
  const fields = fieldsOf(source);
  if (correction?.field === "password") fields.secrets.password.mode = "set";
  return request.kind === "copy" ? { ...fields, name: t("servers.form.copyName", { name: source.name }), favorite: false } : fields;
}

const initial = initialFields();
const fields = ref(structuredClone(initial));
// Другой способ входа — уже правка: форма спросит о ней, если её закрывают.
if (correction?.method) fields.value.authMethod = correction.method;
const form = useTemplateRef("form");
/** Чем плохи поля: своя проверка до отправки и отказ бэкенда. */
const errors = shallowRef<Partial<Record<ServerField, string>>>({});
const problem = shallowRef<FailureWords | null>(null);
const saving = ref(false);
const saved = shallowRef<SavedSecrets | null>({ password: false, keyPassphrase: false, sudoPassword: false });
const sources = shallowRef<SshSources>({ keys: [], entries: [] });
const dirty = computed(() => JSON.stringify(fields.value) !== JSON.stringify(initial));
const title = computed(() => t(`servers.form.${request.kind}Title`));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value || saving.value);
  void readSources();
  if (correction) fieldOf(correction.field)?.focus();
});
onBeforeUnmount(() => release?.());

/** Узнаёт, что сохранено и что есть в `~/.ssh`. Форма работает и без ответов. */
async function readSources(): Promise<void> {
  const [secrets, found] = await Promise.allSettled([source ? savedSecrets(source.id) : saved.value, readSshSources()]);
  saved.value = secrets.status === "fulfilled" ? secrets.value : null;
  if (found.status === "fulfilled") sources.value = found.value;
}

/** Поле, которое исправляют; секреты помечены по-своему. */
function fieldOf(field: LoginCorrection["field"]): HTMLElement | null | undefined {
  return form.value?.querySelector<HTMLElement>(field === "password" ? "[data-server-secret=password] input" : `[data-server-field=${field}]`);
}

/** Поле изменили: прежняя причина к нему уже не относится. */
function touched(field: ServerField): void {
  if (errors.value[field]) errors.value = { ...errors.value, [field]: undefined };
}

/** Показывает причины у полей и ставит курсор в первое из них. */
async function refuse(found: Partial<Record<ServerField, string>>): Promise<void> {
  errors.value = found;
  await nextTick();
  form.value?.querySelector<HTMLElement>("[aria-invalid=true]")?.focus();
}

/** Закрывает форму; набранное без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("servers.confirmClose.title"), text: [t("servers.confirmClose.text")], confirmLabel: t("servers.confirmClose.confirm"), cancelLabel: t("servers.confirmClose.stay") });
  if (agreed) emit("close");
}

/** Сохраняет сервер. О соединениях, которые из-за этого закроются, спрашивает заранее. */
async function submit(connect: boolean): Promise<void> {
  if (saving.value) return;
  problem.value = null;
  const wrong = problemsOf(fields.value);
  if (wrong.length) return refuse(Object.fromEntries(wrong.map(({ field, reason }) => [field, t(`servers.failure.${reason}`)])));
  errors.value = {};
  saving.value = true;
  const draft = draftOf(identity, fields.value);
  try {
    if (await leave(await serverChangeEffect(draft))) {
      emit("saved", await saveServer(draft), identity.isNew, connect);
      return;
    }
    saving.value = false;
  } catch (error) {
    // Поля снова доступны раньше, чем в них ставят курсор: в отключённое поле он не встанет.
    saving.value = false;
    // Отказ назвать мастер-пароль — не сбой: форма остаётся как была.
    if (isServerFailure(error) && error.field) await refuse({ [error.field]: describeServerError(error).title });
    else if (!(error instanceof OperationCancelledError)) problem.value = describeServerError(error);
  }
}
</script>

<template>
  <ModalDialog class="server-dialog" :sticky="dirty || saving" :label="title" data-server-form="dialog" @close="close">
    <form ref="form" class="form" novalidate @submit.prevent="submit(false)">
      <header>
        <h2>{{ title }}</h2>
        <AppButton variant="quiet" icon="close" :disabled="saving" :label="t('servers.form.cancel')" @click="close" />
      </header>
      <!-- Прокручивается обёртка: сам <fieldset> сжаться и прокрутиться не умеет. -->
      <div class="content">
        <fieldset class="fields" :disabled="saving">
          <ServerImport v-if="sources.entries.length" v-model:fields="fields" :entries="sources.entries" :server-id="identity.id" />
          <ServerAddressFields v-model:fields="fields" :errors="errors" :server-id="identity.id" @touched="touched" />
          <ServerLoginFields v-model:fields="fields" :errors="errors" :saved="saved" :copied="request.kind === 'copy'" :keys="sources.keys" @touched="touched" />
          <ServerCardFields v-model:fields="fields" :errors="errors" @touched="touched" />
          <ServerAboutFields v-model:fields="fields" :errors="errors" @touched="touched" />
        </fieldset>
      </div>
      <footer>
        <div v-if="problem" class="problem" role="alert" data-server-form="problem">
          <strong>{{ problem.title }}</strong>
          <code v-if="problem.detail">{{ problem.detail }}</code>
        </div>
        <div class="actions">
          <AppButton :disabled="saving" data-server-form="cancel" @click="close">{{ t("servers.form.cancel") }}</AppButton>
          <AppButton :disabled="saving" data-server-form="save-connect" @click="submit(true)">{{ t("servers.form.saveConnect") }}</AppButton>
          <AppButton type="submit" variant="primary" :disabled="saving" data-server-form="save">{{ t("servers.form.save") }}</AppButton>
        </div>
      </footer>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .server-dialog {
    width: min(680px, calc(100vw - 32px));
  }

  .form {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    padding: 12px 12px 12px 20px;
    border-bottom: 1px solid var(--line);
  }

  h2 {
    font-size: 17px;
    font-weight: 600;
  }

  .content {
    min-height: 0;
    padding: 20px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: 22px;
  }

  footer {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 12px;
    padding: 12px 20px;
    border-top: 1px solid var(--line);
  }

  .problem {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;

    & strong {
      font-weight: 600;
    }

    & code {
      font: 12px var(--mono);
      user-select: text;
    }
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
