<!--
  Переход сервера с пароля на SSH-ключ: выбор ключа, его фраза, ход и итог. Окно
  закрывается только после удачи или по просьбе; отказ виден здесь же, вместе с
  тем, что вход остался по паролю. Созданный ключ после отказа остаётся
  выбранным: второй создавать незачем.
-->
<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { createLoginKey, listLoginKeys, serversThrough, switchToKey } from "@/shared/api/login-keys";
import type { AgentKeyChoice, LoginKeyFile, ServerProfile, ServerSaveResult } from "@/shared/api/models";
import { cancelOperation, operations } from "@/shared/api/operations";
import { listAgentKeys } from "@/shared/api/servers";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { describeKeyLogin, type KeyLoginWords } from "@/shared/lib/key-login-failure";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import TextField from "@/shared/ui/TextField.vue";
import { asksPhrase, choiceOf, fileId, keyOptions, newKey } from "./key-options";
import KeyChoice from "./KeyChoice.vue";
import { phraseProblem, type NewKeyPhrase } from "./new-key";
import NewKeyFields from "./NewKeyFields.vue";
import { knownSettings, useKeys } from "./store";

const { server, leave } = defineProps<{
  server: ServerProfile;
  /** Спрашивает, можно ли закрыть соединения этих серверов. */
  leave: (serverIds: readonly string[]) => Promise<boolean>;
}>();
const emit = defineEmits<{ close: []; switched: [result: ServerSaveResult, keyName: string] }>();
const { t } = useI18n();
const keys = useKeys();
const agentLogins = useAgentLogins();
const form = useTemplateRef("form");

/** Ключи компьютера; `null`, пока их не прочитали. */
const files = shallowRef<readonly LoginKeyFile[] | null>(null);
const agentKeys = shallowRef<readonly AgentKeyChoice[]>([]);
const askingAgent = ref(true);
const chosen = ref("");
/** Фраза выбранного ключа. */
const phrase = ref("");
const fresh = ref<NewKeyPhrase>({ phrase: "", repeated: "", bare: false });
const stage = ref<"idle" | "asking" | "creating" | "switching">("idle");
const problem = shallowRef<KeyLoginWords | null>(null);
/** Причина у поля фразы: выбранного ключа или нового. */
const phraseError = ref("");
const repeatError = ref("");
/** Ключ, созданный в этом окне. */
const created = shallowRef<LoginKeyFile | null>(null);
const cancelled = ref(false);

const options = computed(() => keyOptions(files.value ?? [], agentKeys.value));
const option = computed(() => options.value.find(({ id }) => id === chosen.value) ?? null);
const busy = computed(() => stage.value !== "idle");
/** Ключ из файла, к которому нужна фраза. */
const locked = computed(() => (option.value?.kind === "file" && asksPhrase(option.value.file) ? option.value.file : null));
const byAgent = computed(() => option.value?.kind === "agent" || agentLogins.isUsedBy(server.id));
const running = computed(() => operations.value.active.find(({ command, serverId }) => command === "switch_to_key" && serverId === server.id));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation();
  void read();
});
onBeforeUnmount(() => release?.());

/** Собирает ключи. Молчащий агент не задерживает файлы, а недоступный — не ошибка. */
async function read(): Promise<void> {
  const agent = listAgentKeys("", "").then(({ keys: found }) => { agentKeys.value = found; }, () => undefined)
    .then(() => { askingAgent.value = false; });
  try {
    files.value = await listLoginKeys(server.id);
  } catch (error) {
    files.value = [];
    problem.value = describeKeyLogin(error);
  }
  await agent;
  if (!chosen.value && !options.value.some(({ usable }) => usable)) chosen.value = newKey;
}

/** Выбрали другой ключ: прежние причины к нему не относятся. */
function choose(id: string): void {
  chosen.value = id;
  [phrase.value, phraseError.value, repeatError.value, problem.value, cancelled.value] = ["", "", "", null, false];
}

/** Создаёт ключ и выбирает его; дальше это обычный ключ из файла. */
async function create(): Promise<void> {
  const { bare, phrase: words } = fresh.value;
  const made = await createLoginKey(bare ? null : words);
  files.value = [...(files.value ?? []), made];
  created.value = made;
  chosen.value = fileId(made.path);
  phrase.value = bare ? "" : words;
  fresh.value = { phrase: "", repeated: "", bare: false };
}

/** Проверяет введённое до того, как о чём-то спрашивать. */
function isReady(): boolean {
  [phraseError.value, repeatError.value, problem.value, cancelled.value] = ["", "", null, false];
  if (chosen.value !== newKey) return option.value !== null;
  const wrong = phraseProblem(fresh.value);
  if (!wrong) return true;
  const text = t(`keys.switch.phraseProblem.${wrong.reason}`);
  if (wrong.field === "phrase") phraseError.value = text;
  else repeatError.value = text;
  return false;
}

/** Ставит курсор в поле с ошибкой: в небольшом окне его могло быть не видно. */
async function showWrong(): Promise<void> {
  await nextTick();
  form.value?.querySelector<HTMLElement>("[aria-invalid=true]")?.focus();
}

/** Переводит сервер. О работе, которая оборвётся, спрашивает до первого изменения. */
async function submit(): Promise<void> {
  if (busy.value) return;
  if (!isReady()) return showWrong();
  stage.value = "asking";
  try {
    if (!(await leave(await serversThrough(server.id)))) return;
    if (chosen.value === newKey) {
      stage.value = "creating";
      await create();
    }
    if (!option.value) return;
    stage.value = "switching";
    const { name } = option.value;
    emit("switched", await switchToKey(server.id, choiceOf(option.value, phrase.value), knownSettings(keys.stateOf(server.id)), name), name);
  } catch (error) {
    if (error instanceof OperationCancelledError) cancelled.value = true;
    else refuse(describeKeyLogin(error));
  } finally {
    // Поля снова доступны раньше, чем в них ставят курсор: в отключённое поле он не встанет.
    stage.value = "idle";
    if (phraseError.value) void showWrong();
  }
}

/** Показывает отказ: о фразе — у её поля, остальное — внизу окна. */
function refuse(words: KeyLoginWords): void {
  if (words.aboutPhrase && locked.value) phraseError.value = words.title;
  else problem.value = words;
}

/** Закрывает окно, а идущий переход отменяет: он либо не начнётся, либо дойдёт до конца. */
function close(): void {
  if (!busy.value) emit("close");
  else if (running.value) cancelOperation(running.value.id);
}
</script>

<template>
  <ModalDialog class="switch-dialog" sticky :label="t('keys.switch.title')" data-switch="dialog" @close="close">
    <form ref="form" class="form" novalidate @submit.prevent="submit">
      <header>
        <h2>{{ t("keys.switch.title") }}</h2>
        <p class="muted">{{ server.name }} · {{ server.username }}@{{ server.host }}</p>
      </header>
      <!-- Прокручивается обёртка: сам <fieldset> сжаться и прокрутиться не умеет. -->
      <div class="content">
        <fieldset class="fields" :disabled="busy">
          <ul class="facts">
            <li>{{ t("keys.switch.facts.key", { user: server.username }) }}</li>
            <li>{{ t("keys.switch.facts.check") }}</li>
            <li>{{ t("keys.switch.facts.password") }}</li>
            <li>{{ t("keys.switch.facts.connections") }}</li>
          </ul>
          <KeyChoice v-if="files" :model-value="chosen" :options="options" :asking="askingAgent" :disabled="busy" @update:model-value="choose">
            <NewKeyFields v-if="chosen === newKey" v-model="fresh" :errors="{ phrase: phraseError, repeated: repeatError }" />
            <TextField v-if="locked" v-model="phrase" type="password" autocomplete="off" :label="t('keys.switch.phrase')" :hint="locked.state === 'phraseUnknown' ? t('keys.switch.phraseLocked') : ''" :error="phraseError" data-switch="phrase" />
            <p v-if="byAgent" class="muted" data-switch="agent">{{ t("connect.agent.check") }}</p>
          </KeyChoice>
          <p v-else class="muted" role="status">{{ t("keys.switch.reading") }}</p>
        </fieldset>
      </div>
      <footer>
        <p v-if="created" class="muted" role="status" data-switch="created">{{ t("keys.switch.created", { path: created.path }) }}</p>
        <div v-if="problem" class="problem" role="alert" data-switch="problem">
          <strong>{{ problem.title }}</strong>
          <p v-for="line in problem.lines" :key="line">{{ line }}</p>
        </div>
        <p v-if="cancelled" role="status" data-switch="cancelled">{{ t("keys.switch.cancelled") }}</p>
        <p v-if="stage === 'creating' || stage === 'switching'" role="status" data-switch="stage">{{ t(`keys.switch.stage.${stage}`) }}</p>
        <div class="actions">
          <AppButton :disabled="busy && !running" data-switch="cancel" @click="close">{{ t("keys.switch.cancel") }}</AppButton>
          <AppButton type="submit" variant="primary" :disabled="busy || !chosen" data-switch="submit">{{ t(chosen === newKey ? "keys.switch.createAndGo" : "keys.switch.go") }}</AppButton>
        </div>
      </footer>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .switch-dialog {
    width: min(600px, calc(100vw - 32px));
  }

  .form {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  header,
  footer {
    display: flex;
    flex: none;
    flex-direction: column;
    gap: 4px;
    padding: 14px 20px;
    border-bottom: 1px solid var(--line);
    overflow-wrap: anywhere;
  }

  footer {
    gap: 10px;
    max-height: 45vh;
    border-top: 1px solid var(--line);
    border-bottom: none;
    overflow-y: auto;
  }

  h2 {
    font-size: 17px;
    font-weight: 600;
  }

  .content {
    min-height: 0;
    padding: 16px 20px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .facts {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-left: 18px;
    list-style: disc;
  }

  .muted {
    color: var(--muted);
  }

  .problem {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    white-space: pre-wrap;

    & strong {
      font-weight: 600;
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
