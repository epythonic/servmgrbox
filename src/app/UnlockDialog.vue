<!--
  Вопрос о мастер-пароле: ввести его или, если хранилища ещё нет, придумать.
  Окно само отпирает хранилище и закрывается, только когда это удалось:
  неверный пароль оставляет вопрос на экране.
-->
<script setup lang="ts">
import { nextTick, ref, shallowRef, useTemplateRef } from "vue";
import { useI18n } from "vue-i18n";
import { unlockVault } from "@/shared/api/vault";
import { describeCredentialError, type FailureWords } from "@/shared/lib/credential-failure";
import { newPasswordProblem } from "@/shared/lib/master-password";
import AppButton from "@/shared/ui/AppButton.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import TextField from "@/shared/ui/TextField.vue";

const { setup } = defineProps<{ setup: boolean }>();
const emit = defineEmits<{ answer: [unlocked: boolean] }>();
const { t } = useI18n();
const form = useTemplateRef("form");
const password = ref("");
const repeated = ref("");
const busy = ref(false);
const problem = shallowRef<FailureWords | null>(null);

/** Отпирает хранилище введённым паролем. */
async function submit(): Promise<void> {
  if (busy.value) return;
  const wrong = setup ? newPasswordProblem(password.value, repeated.value) : null;
  problem.value = wrong && { title: t(`vault.failure.${wrong}`), detail: "" };
  if (wrong) return;
  busy.value = true;
  try {
    await unlockVault(password.value);
    emit("answer", true);
    return;
  } catch (error) {
    problem.value = describeCredentialError(error);
  }
  busy.value = false;
  await nextTick();
  form.value?.querySelector("input")?.select();
}

/** Отказывается отвечать; пока пароль проверяется, отказаться уже нельзя. */
function refuse(): void {
  if (!busy.value) emit("answer", false);
}
</script>

<template>
  <ModalDialog sticky :label="t(setup ? 'questions.unlock.setupTitle' : 'questions.unlock.title')" data-question="unlock" @close="refuse">
    <form ref="form" class="question" novalidate @submit.prevent="submit">
      <h2>{{ t(setup ? "questions.unlock.setupTitle" : "questions.unlock.title") }}</h2>
      <p>{{ t(setup ? "questions.unlock.setupText" : "questions.unlock.text") }}</p>
      <TextField v-model="password" type="password" autofocus :readonly="busy" :autocomplete="setup ? 'new-password' : 'current-password'" :label="t('vault.fields.master')" :hint="setup ? t('vault.fields.lengthHint') : ''" data-question="password" />
      <TextField v-if="setup" v-model="repeated" type="password" :readonly="busy" autocomplete="new-password" :label="t('vault.fields.repeat')" data-question="repeat" />
      <p v-if="problem" class="problem" role="alert" data-question="problem">{{ problem.title }}<template v-if="problem.detail"> {{ problem.detail }}</template></p>
      <p v-if="!setup" class="muted">{{ t("questions.unlock.forgotten") }}</p>
      <div class="actions">
        <AppButton :disabled="busy" data-question="refuse" @click="refuse">{{ t("questions.unlock.refuse") }}</AppButton>
        <AppButton type="submit" variant="primary" :disabled="busy" data-question="agree">{{ t(setup ? "questions.unlock.create" : "questions.unlock.unlock") }}</AppButton>
      </div>
    </form>
  </ModalDialog>
</template>

<style scoped>
@layer components {
  .question {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 20px;
    overflow: auto;
    line-height: 1.5;
  }

  h2 {
    font-size: 17px;
    font-weight: 600;
  }

  .muted {
    color: var(--muted);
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
    margin-top: 4px;
  }
}
</style>
