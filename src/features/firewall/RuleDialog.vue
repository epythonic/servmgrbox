<!--
  Форма нового правила. Введённое принадлежит окну: обновление списка его не
  меняет, а отказ сервера не закрывает форму. Порт и источник проверяет
  бэкенд, не обращаясь к серверу; ошибка названа под своим полем.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { NewFirewallRule } from "@/shared/api/models";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { addRule, checkRule, failureLines, isSettled } from "./actions";
import { portNumber, ruleNotice } from "./rules";

const { serverId, enabled } = defineProps<{
  serverId: string;
  /** Файрвол включён: запрет будет проверен новым соединением. */
  enabled: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const agentLogins = useAgentLogins();

const effect = ref<NewFirewallRule["effect"]>("allow");
const port = ref("");
const protocol = ref<NewFirewallRule["protocol"]>("tcp");
const source = ref("");
const portField = useTemplateRef("portField");
const sourceField = useTemplateRef("sourceField");
/** Почему порт или источник не годится; пусто, пока ошибок нет. */
const badPort = shallowRef<readonly string[]>([]);
const badSource = shallowRef<readonly string[]>([]);
/** Источник так, как его запишет файрвол, если введено не то же самое. */
const written = ref<string | null>(null);
/** Почему не вышло добавить. */
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const dirty = computed(() => port.value.trim() !== "" || source.value.trim() !== "");
/** Что будет с этим правилом после добавления. */
const hints = computed(() => [
  ...(effect.value === "deny" ? [t("firewall.form.denyFirst")] : []),
  ...(enabled ? (effect.value === "deny" ? [t("firewall.form.checked"), ...agentLogins.checkWarning(serverId)] : []) : [t("firewall.form.off")]),
]);

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value || saving.value);
  portField.value?.focus();
});
onBeforeUnmount(() => release?.());

/** Источник для бэкенда: пустое поле — все адреса. */
function sourceOf(text: string): string | null {
  return text.trim() || null;
}

// Поля проверяются порознь: ошибка в одном не прячет ошибку в другом.
watch(port, async (entered) => {
  problem.value = [];
  let refusal: readonly string[] = [];
  if (entered.trim()) {
    try {
      await checkRule({ effect: "allow", port: portNumber(entered), protocol: "tcp", source: null });
    } catch (error) {
      refusal = failureLines(error);
    }
  }
  if (entered === port.value) badPort.value = refusal;
});
watch(source, async (entered) => {
  problem.value = [];
  let refusal: readonly string[] = [];
  let found: string | null = null;
  if (entered.trim()) {
    try {
      found = (await checkRule({ effect: "allow", port: 1, protocol: "tcp", source: sourceOf(entered) })).source;
    } catch (error) {
      refusal = failureLines(error);
    }
  }
  if (entered === source.value) [badSource.value, written.value] = [refusal, found === entered.trim() ? null : found];
});

/** Закрывает форму; введённое без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("firewall.confirm.closeTitle"), text: [t("firewall.confirm.closeText")], confirmLabel: t("firewall.confirm.close"), cancelLabel: t("firewall.confirm.stay") });
  if (agreed) emit("close");
}

/** Отправляет правило, если поля годятся; иначе возвращает к полю с ошибкой. */
async function submit(): Promise<void> {
  if (saving.value) return;
  if (badPort.value.length || !port.value.trim()) return portField.value?.focus();
  if (badSource.value.length) return sourceField.value?.focus();
  saving.value = true;
  problem.value = [];
  const outcome = await addRule(serverId, { effect: effect.value, port: portNumber(port.value), protocol: protocol.value, source: sourceOf(source.value) });
  saving.value = false;
  if (isSettled(outcome)) emit("close");
  else if (outcome.status === "failed") problem.value = failureLines(outcome.error);
  else if (outcome.status === "cancelled") problem.value = [t("firewall.outcome.cancelled")];
  else if (outcome.status !== "declined") problem.value = ruleNotice(outcome, "add", enabled).text;
}
</script>

<template>
  <ModalDialog :label="t('firewall.form.title')" data-firewall="form" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("firewall.form.title") }}</h2>

      <fieldset :disabled="saving">
        <legend>{{ t("firewall.form.effect") }}</legend>
        <label class="choice"><input v-model="effect" type="radio" name="firewall-effect" value="allow" data-firewall="effect-allow" />{{ t("firewall.form.allow") }}</label>
        <label class="choice"><input v-model="effect" type="radio" name="firewall-effect" value="deny" data-firewall="effect-deny" />{{ t("firewall.form.deny") }}</label>
      </fieldset>

      <div class="pair">
        <div class="field">
          <label for="firewall-port">{{ t("firewall.form.port") }}</label>
          <input id="firewall-port" ref="portField" v-model="port" inputmode="numeric" :readonly="saving" :aria-invalid="badPort.length > 0" aria-describedby="firewall-port-error" autocomplete="off" data-firewall="form-port" />
        </div>
        <div class="field">
          <label for="firewall-protocol">{{ t("firewall.form.protocol") }}</label>
          <select id="firewall-protocol" v-model="protocol" :disabled="saving" data-firewall="form-protocol">
            <option value="tcp">TCP</option>
            <option value="udp">UDP</option>
          </select>
        </div>
        <p id="firewall-port-error" class="answer error" role="status" data-firewall="port-error">{{ badPort.join(" ") }}</p>
      </div>

      <div class="field">
        <label for="firewall-source">{{ t("firewall.form.source") }}</label>
        <input id="firewall-source" ref="sourceField" v-model="source" class="mono" :readonly="saving" :aria-invalid="badSource.length > 0" aria-describedby="firewall-source-hint firewall-source-answer" autocomplete="off" autocapitalize="off" spellcheck="false" data-firewall="form-source" />
        <p id="firewall-source-hint" class="muted">{{ t("firewall.form.sourceHint") }}</p>
        <!-- Место под ответ есть всегда: появившись, он не сдвигает кнопки под курсором. -->
        <p id="firewall-source-answer" :class="['answer', { error: badSource.length }]" role="status" data-firewall="source-answer">{{ badSource.length ? badSource.join(" ") : written ? t("firewall.form.written", { source: written }) : "" }}</p>
      </div>

      <div class="hints" role="status" data-firewall="hints"><p v-for="hint in hints" :key="hint" class="muted">{{ hint }}</p></div>
      <div v-if="problem.length" class="problem" role="alert" data-firewall="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>

      <div class="actions">
        <AppButton :disabled="saving" data-firewall="cancel" @click="close">{{ t("firewall.form.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="saving || !port.trim()" data-firewall="submit">{{ t("firewall.form.add") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 20px;
    overflow: auto;
  }

  h2 {
    font-size: 16px;
    font-weight: 600;
  }

  fieldset {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 20px;
    margin: 0;
    padding: 0;
    border: 0;

    & legend {
      margin-block-end: 6px;
      padding: 0;
    }
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .pair {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
    gap: 6px 14px;

    & .answer {
      grid-column: 1 / -1;
    }
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & :is(input, select) {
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
  }

  .mono {
    font-family: var(--mono);
  }

  .answer {
    min-height: 1.5em;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }

  .error {
    color: var(--err);
  }

  .hints {
    min-height: 4.5em;
  }

  .problem {
    padding: 8px 12px;
    border: 1px solid var(--err);
    border-radius: 6px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
