<!--
  Хранилище паролей: заперто ли оно, запирание, смена мастер-пароля и сброс.
  Открытых соединений ни одно из этих действий не касается.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { CredentialStatus } from "@/shared/api/models";
import { lockVault, vaultStatus } from "@/shared/api/vault";
import { describeCredentialError, type FailureWords } from "@/shared/lib/credential-failure";
import { holdNavigation } from "@/shared/lib/navigation-lock";
import { questionOpen } from "@/shared/lib/questions";
import AppButton from "@/shared/ui/AppButton.vue";
import ChoiceField from "@/shared/ui/ChoiceField.vue";
import ModalDialog from "@/shared/ui/ModalDialog.vue";
import ChangePasswordForm from "./ChangePasswordForm.vue";
import ResetVaultForm from "./ResetVaultForm.vue";

const emit = defineEmits<{ close: [] }>();
/** Срок простоя до запирания, минут; 0 — никогда, `null` — не выбирали. */
const lockMinutes = defineModel<number | null>("lockMinutes", { required: true });
/** Сроки, которые принимает бэкенд; без выбора он берёт `usualDelay`. */
const delays = [5, 15, 30, 60, 0] as const;
const usualDelay = 30;
const delay = computed({
  get: () => String(lockMinutes.value ?? usualDelay),
  set: (value) => { lockMinutes.value = Number(value); },
});
/** Хранилище запирается и само: показанное состояние сверяется через это время. */
const recheckMs = 10_000;
const { t } = useI18n();
const status = shallowRef<CredentialStatus | null>(null);
const problem = shallowRef<FailureWords | null>(null);
/** Что открыто вместо списка действий. */
const form = ref<"change" | "reset" | null>(null);
/** Чем кончилось последнее действие. */
const done = ref<"locked" | "changed" | "reset" | null>(null);
/** Действие идёт: закрывать окно рано, его итог ещё не известен. */
const busy = ref(false);
/** Состояние одним словом; пусто, пока оно не прочитано. */
const state = computed(() => {
  if (!status.value) return null;
  if (status.value.unlocked) return "unlocked";
  return status.value.configured ? "locked" : "absent";
});

let release: (() => void) | undefined;
let recheck: number | undefined;
onMounted(() => {
  recheck = window.setInterval(() => { if (!busy.value) void refresh(); }, recheckMs);
  release = holdNavigation(() => busy.value);
  void perform(vaultStatus(), null);
});
onBeforeUnmount(() => {
  release?.();
  window.clearInterval(recheck);
});

/** Ждёт команду хранилища и показывает новое состояние или причину отказа. */
async function perform(command: Promise<CredentialStatus>, outcome: typeof done.value): Promise<void> {
  busy.value = true;
  problem.value = null;
  done.value = null;
  try {
    status.value = await command;
    done.value = outcome;
    form.value = null;
  } catch (error) {
    problem.value = describeCredentialError(error);
  }
  busy.value = false;
}

/** Перечитывает состояние после вопроса операции: ответ на него отпирает хранилище поверх этого окна. */
async function refresh(): Promise<void> {
  const shown = status.value;
  try {
    const now = await vaultStatus();
    // Пока ждали ответа, могли начать действие: его итог новее.
    if (busy.value || status.value !== shown) return;
    if (now.unlocked !== shown?.unlocked) done.value = null;
    status.value = now;
  } catch {
    // Прежнее состояние остаётся на экране, а сбой покажет следующее действие.
  }
}
watch(questionOpen, (asked) => { if (!asked) void refresh(); });

/** Открывает форму действия; прежние сообщения к ней не относятся. */
function show(next: typeof form.value): void {
  form.value = next;
  problem.value = null;
  done.value = null;
}

/** Возвращает к списку действий, а из него закрывает окно. */
function close(): void {
  if (busy.value) return;
  if (form.value) show(null);
  else emit("close");
}
</script>

<template>
  <ModalDialog :sticky="form !== null || busy" :label="t('vault.title')" data-vault="dialog" @close="close">
    <header>
      <h2>{{ t("vault.title") }}</h2>
      <AppButton variant="quiet" icon="close" data-vault="close" :disabled="busy" :label="t('vault.close')" @click="emit('close')" />
    </header>
    <div class="content">
      <div v-if="state" class="state" data-vault="state">
        <strong>{{ t(`vault.state.${state}`) }}</strong>
        <p>{{ t(`vault.about.${state}`) }}</p>
      </div>
      <p v-if="done" class="done" role="status" data-vault="done">{{ t(`vault.done.${done}`) }}</p>
      <p v-if="problem" class="problem" role="alert" data-vault="problem">{{ problem.title }}<code v-if="problem.detail">{{ problem.detail }}</code></p>
      <ChangePasswordForm v-if="form === 'change'" :busy="busy" @cancel="show(null)" @submitted="perform($event, 'changed')" />
      <ResetVaultForm v-else-if="form === 'reset'" :busy="busy" @cancel="show(null)" @submitted="perform($event, 'reset')" />
      <div v-else-if="state" class="actions">
        <AppButton v-if="state === 'unlocked'" :disabled="busy" data-vault="lock" @click="perform(lockVault(), 'locked')">{{ t("vault.lock") }}</AppButton>
        <AppButton v-if="status?.configured" :disabled="busy" data-vault="change" @click="show('change')">{{ t("vault.change.open") }}</AppButton>
        <AppButton v-if="status?.configured" class="danger" :disabled="busy" data-vault="reset" @click="show('reset')">{{ t("vault.reset.open") }}</AppButton>
      </div>
      <ChoiceField v-if="!form && status?.configured" v-model="delay" :label="t('vault.autoLock.label')" data-vault="auto-lock">
        <option v-for="minutes in delays" :key="minutes" :value="String(minutes)">{{ minutes ? t("vault.autoLock.after", { count: minutes }, minutes) : t("vault.autoLock.never") }}</option>
        <template #note><p>{{ t("vault.autoLock.about") }}</p></template>
      </ChoiceField>
    </div>
  </ModalDialog>
</template>

<style scoped>
@layer components {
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
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-height: 0;
    padding: 20px;
    overflow-y: auto;
    line-height: 1.5;
  }

  .state {
    display: flex;
    flex-direction: column;
    gap: 4px;

    & strong {
      font-weight: 600;
    }

    & p {
      color: var(--muted);
    }
  }

  .done,
  .problem {
    padding: 8px 12px;
    border: 1px solid var(--line-strong);
    border-radius: 6px;
    overflow-wrap: anywhere;
  }

  .problem {
    border-color: var(--err);
    background: var(--err-soft);

    & code {
      display: block;
      font: 12px var(--mono);
      user-select: text;
    }
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;

    & .danger {
      border-color: var(--err);
      color: var(--err);
    }
  }
}
</style>
