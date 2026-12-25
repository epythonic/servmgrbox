<!-- Выбранный пользователь: может ли он войти и почему, что с ним можно сделать. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountLogin, AccountUser } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import { isClosed, loginNote, userLimit } from "./accounts";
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
const closed = computed(() => isClosed(login));

const notes = computed(() => [
  loginNote(user, login),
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
    <AppButton icon="users" :disabled="acting" data-users="groups" @click="emit('groups')">{{ t("accounts.details.groups") }}</AppButton>
    <template v-if="user.local">
      <AppButton icon="key" :disabled="acting" data-users="password" @click="emit('password')">{{ t("accounts.details.password") }}</AppButton>
      <AppButton v-if="canChangeShell" icon="terminalSmall" :disabled="acting" data-users="shell" @click="emit('shell')">{{ t("accounts.details.shell") }}</AppButton>
    </template>
    <template v-if="lockable">
      <AppButton v-if="closed" :disabled="acting" data-users="unlock" @click="emit('unlock')">{{ t("accounts.details.unlock") }}</AppButton>
      <AppButton v-else :disabled="acting" data-users="lock" @click="emit('lock')">{{ t("accounts.details.lock") }}</AppButton>
    </template>
    <AppButton v-if="limit === null" icon="trash" :disabled="acting" data-users="remove" @click="emit('remove')">{{ t("accounts.details.remove") }}</AppButton>
  </RecordDetails>
</template>
