<!--
  Форма добавления ключа. Введённое принадлежит окну: обновление списка его не
  меняет, а отказ сервера не закрывает форму. Под полем видно, какой это ключ,
  или почему он не годится. Закрытый ключ убирается из поля раньше, чем о нём
  узнаёт хоть одна команда.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { KeyPreview } from "@/shared/api/models";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import { addKey, failureLines, inspectKey } from "./actions";
import { kindText, limitLines, looksPrivate } from "./keys";
import { useKeys } from "./store";

const { serverId } = defineProps<{ serverId: string }>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const store = useKeys();

const text = ref("");
const field = useTemplateRef("field");
/** Разобранный ключ; `null`, пока его нет или он не годится. */
const preview = shallowRef<KeyPreview | null>(null);
/** Почему введённое не годится. */
const refusal = shallowRef<readonly string[]>([]);
/** Вставили закрытый ключ: поле очищено, и об этом сказано. */
const wasPrivate = ref(false);
/** Почему не вышло добавить. */
const problem = shallowRef<readonly string[]>([]);
const saving = ref(false);
const dirty = computed(() => text.value.trim() !== "");
const present = computed(() => preview.value !== null && (store.stateOf(serverId).list?.keys.some((key) => key.fingerprint === preview.value?.fingerprint) ?? false));

let release: (() => void) | undefined;
onMounted(() => {
  release = holdNavigation(() => dirty.value);
  field.value?.focus();
});
onBeforeUnmount(() => release?.());

// Проверка идёт сразу за вводом, до отрисовки: закрытый ключ не должен попасть
// ни в команду, ни на экран.
watch(text, async (entered) => {
  if (looksPrivate(entered)) {
    text.value = "";
    [preview.value, refusal.value, wasPrivate.value] = [null, [], true];
    return;
  }
  // Поле очистила сама форма: объяснение, почему, остаётся до нового ввода.
  if (!entered.trim()) {
    [preview.value, refusal.value] = [null, []];
    return;
  }
  wasPrivate.value = false;
  problem.value = [];
  try {
    const found = await inspectKey(entered);
    if (entered === text.value) [preview.value, refusal.value] = [found, []];
  } catch (error) {
    if (entered === text.value) [preview.value, refusal.value] = [null, failureLines(error)];
  }
}, { flush: "sync" });

/** Закрывает форму; введённое без спроса не пропадает. */
async function close(): Promise<void> {
  if (saving.value) return;
  const agreed = !dirty.value || await confirmAction({ title: t("keys.confirm.closeTitle"), text: [t("keys.confirm.closeText")], confirmLabel: t("keys.confirm.close"), cancelLabel: t("keys.confirm.back") });
  if (agreed) emit("close");
}

/** Отправляет введённый ключ, если он разобран. */
async function submit(): Promise<void> {
  if (saving.value || !preview.value) return;
  saving.value = true;
  problem.value = [];
  const outcome = await addKey(serverId, text.value, preview.value);
  saving.value = false;
  if (outcome.status === "done" || outcome.status === "alreadyPresent") emit("close");
  else problem.value = outcome.status === "failed" ? failureLines(outcome.error) : [t(`keys.outcome.${outcome.status}`)];
}
</script>

<template>
  <ModalDialog :label="t('keys.form.title')" data-keys="form" @close="close">
    <form class="form" @submit.prevent="submit">
      <h2>{{ t("keys.form.title") }}</h2>
      <div class="field">
        <label for="public-key">{{ t("keys.form.label") }}</label>
        <textarea id="public-key" ref="field" v-model="text" rows="5" :readonly="saving" :aria-invalid="refusal.length > 0 || wasPrivate" aria-describedby="public-key-hint public-key-answer" autocomplete="off" autocapitalize="off" spellcheck="false" data-keys="form-text" />
        <p id="public-key-hint" class="muted">{{ t("keys.form.hint") }}</p>
      </div>

      <!-- Место под ответ есть всегда: появившись, он не сдвигает кнопки под курсором. -->
      <div id="public-key-answer" class="answer" role="status">
        <p v-if="wasPrivate" class="error" data-keys="was-private">{{ t("keys.form.privateKey") }}</p>
        <p v-for="line in refusal" :key="line" class="error" data-keys="refusal">{{ line }}</p>
        <div v-if="preview" data-keys="preview">
          <p><strong>{{ preview.comment || t("keys.form.noComment") }}</strong> · {{ kindText(preview) }}</p>
          <p><code>{{ preview.fingerprint }}</code></p>
          <p v-for="limit in limitLines(preview)" :key="limit.id" class="muted">{{ limit.label }}: {{ limit.value }}</p>
          <p v-if="preview.unknownOptions.length" class="muted">{{ t("keys.explain.unknownOptions", { options: preview.unknownOptions.join(", ") }) }}</p>
          <p v-if="present && !saving" class="warn" data-keys="present">{{ t("keys.form.present") }}</p>
        </div>
      </div>
      <div v-if="problem.length" class="problem" role="alert" data-keys="problem"><p v-for="line in problem" :key="line">{{ line }}</p></div>

      <div class="actions">
        <AppButton :disabled="saving" data-keys="cancel" @click="close">{{ t("keys.form.cancel") }}</AppButton>
        <AppButton variant="primary" type="submit" :disabled="saving || preview === null" data-keys="submit">{{ t("keys.form.add") }}</AppButton>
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

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;

    & textarea {
      width: 100%;
      padding: 6px 10px;
      border: 1px solid var(--line-strong);
      border-radius: 6px;
      background: var(--bg);
      font-family: var(--mono);
      overflow-wrap: anywhere;
      resize: vertical;

      &[aria-invalid="true"] {
        border-color: var(--err);
      }
    }
  }

  .answer {
    min-height: 64px;
    overflow-wrap: anywhere;

    & code {
      font-family: var(--mono);
      font-size: 13px;
    }
  }

  .muted {
    color: var(--muted);
  }

  .error {
    color: var(--err);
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
    white-space: pre-wrap;
  }

  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
}
</style>
