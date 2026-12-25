<!-- Выбранный пользователь: может ли он войти и почему, что с ним можно сделать. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountLogin, AccountUser } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { canLock, canUnlock, loginNote, userLimit } from "./accounts";
import RecordDetails from "./RecordDetails.vue";

const { user, login, canChangeShell } = defineProps<{
  user: AccountUser;
  /** Состояние входа; `null`, если неизвестно. */
  login: AccountLogin | null;
  canChangeShell: boolean;
  /** Изменение ещё не кончилось. */
  acting: boolean;
}>();
const emit = defineEmits<{ groups: []; password: []; shell: []; lock: []; unlock: []; remove: []; clear: [] }>();
const { t } = useI18n();
const format = useFormatters();

const limit = computed(() => userLimit(user));
/** Системную запись не удаляют, но закрыть ей вход можно. */
const lockable = computed(() => limit.value === null || limit.value === "isSystem");
/** Пароль закрыт, а вход ещё нет: предлагаются и блокировка, и разблокировка. */
const halfClosed = computed(() => lockable.value && canLock(login) && canUnlock(login));

const notes = computed(() => [
  loginNote(user, login),
  ...(halfClosed.value ? [t("accounts.details.halfClosed")] : []),
  ...(limit.value ? [t(`accounts.details.${limit.value}`)] : []),
  ...(user.local && !canChangeShell ? [t("accounts.details.noShellTool")] : []),
]);
const facts = computed(() => {
  const { lastLogin } = user;
  const seen = lastLogin.status === "known"
    ? (lastLogin.from ? t("accounts.lastLogin.from", { time: format.dateTime(Date.parse(lastLogin.at)), from: lastLogin.from }) : format.dateTime(Date.parse(lastLogin.at)))
    : t(`accounts.lastLogin.${lastLogin.status}`);
  return [
    { id: "home", value: user.home },
    { id: "shell", value: user.shell },
    { id: "primaryGroup", value: user.primaryGroup ?? "" },
    { id: "supplementaryGroups", value: user.supplementaryGroups.join(", ") },
    { id: "lastLogin", value: lastLogin.status === "absent" ? `${seen}. ${t("accounts.details.lastLoginNote")}` : seen },
    { id: "expiresOn", value: login?.state === "locked" ? "" : login?.expiresOn ?? "" },
  ].filter((fact) => fact.value).map((fact) => ({ ...fact, label: t(`accounts.details.${fact.id}`) }));
});
</script>

<template>
  <RecordDetails :name="user.name" :notes="notes" :facts="facts" @clear="emit('clear')">
    <AppButton icon="users" :disabled="acting" :title="t('accounts.details.groups')" :aria-label="t('accounts.details.groups')" data-users="open-groups" @click="emit('groups')"><span class="label">{{ t("accounts.details.groups") }}</span></AppButton>
    <template v-if="user.local">
      <AppButton icon="key" :disabled="acting" :title="t('accounts.details.password')" :aria-label="t('accounts.details.password')" data-users="open-password" @click="emit('password')"><span class="label">{{ t("accounts.details.password") }}</span></AppButton>
      <AppButton v-if="canChangeShell" icon="terminalSmall" :disabled="acting" :title="t('accounts.details.shell')" :aria-label="t('accounts.details.shell')" data-users="open-shell" @click="emit('shell')"><span class="label">{{ t("accounts.details.shell") }}</span></AppButton>
    </template>
    <template v-if="lockable">
      <AppButton v-if="canUnlock(login)" :disabled="acting" data-users="unlock" @click="emit('unlock')">{{ t("accounts.details.unlock") }}</AppButton>
      <AppButton v-if="canLock(login)" :disabled="acting" data-users="lock" @click="emit('lock')">{{ t("accounts.details.lock") }}</AppButton>
    </template>
    <AppButton v-if="limit === null" icon="trash" :disabled="acting" :title="t('accounts.details.remove')" :aria-label="t('accounts.details.remove')" data-users="remove" @click="emit('remove')"><span class="label">{{ t("accounts.details.remove") }}</span></AppButton>
  </RecordDetails>
</template>

<style scoped>
@layer components {
  /* Уже этого подписи кнопок не оставляют места имени; у значков остаются подсказки. */
  @container users-under (width < 620px) {
    .label {
      display: none;
    }
  }
}
</style>
