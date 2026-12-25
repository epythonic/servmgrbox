<!--
  Экран «Пользователи и группы» одного сервера: кто на нём есть, кто может войти
  и в каких группах состоит. Пока экран на странице и окно видно, записи
  перечитываются сами; неудачное чтение показанного не стирает. Состояние входа
  видит только root: без него оно названо неизвестным.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountRemovalPlan, AccountUser, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describeAccountFailure } from "@/shared/lib/account-failure";
import { usePolling } from "@/shared/lib/polling";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import { loginOf, needsUser, passwordEffect, refreshPeriodMs, visibleGroups, visibleUsers } from "./accounts";
import AccountsToolbar from "./AccountsToolbar.vue";
import { lockUser, planRemoval, removeGroup, unlockUser } from "./actions";
import GroupDetails from "./GroupDetails.vue";
import GroupsDialog from "./GroupsDialog.vue";
import GroupTable from "./GroupTable.vue";
import LoginsGap from "./LoginsGap.vue";
import NewGroupDialog from "./NewGroupDialog.vue";
import NewUserDialog from "./NewUserDialog.vue";
import PasswordDialog from "./PasswordDialog.vue";
import RemoveUserDialog from "./RemoveUserDialog.vue";
import ShellDialog from "./ShellDialog.vue";
import { useAccounts } from "./store";
import UserDetails from "./UserDetails.vue";
import UserTable from "./UserTable.vue";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useAccounts();

/** Открытая форма. Запись в ней — какой она была при открытии: список под формой обновляется. */
type OpenForm =
  | { kind: "newUser" | "newGroup" }
  | { kind: "groups" | "password" | "shell"; user: AccountUser }
  | { kind: "remove"; plan: AccountRemovalPlan };
const form = shallowRef<OpenForm | null>(null);

const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const users = computed(() => visibleUsers(list.value?.users ?? [], state.value.query, state.value.filter));
const groups = computed(() => visibleGroups(list.value?.groups ?? [], state.value.query, state.value.filter));
const onUsers = computed(() => state.value.tab === "users");
const shown = computed(() => (onUsers.value ? users.value.length : groups.value.length));
const total = computed(() => (onUsers.value ? list.value?.users.length : list.value?.groups.length) ?? 0);
const user = computed(() => list.value?.users.find((item) => item.name === state.value.selected.users) ?? null);
const group = computed(() => list.value?.groups.find((item) => item.name === state.value.selected.groups) ?? null);
const login = computed(() => user.value && loginOf(user.value, state.value.logins));
const failure = computed(() => describeAccountFailure(state.value.error));

/** Первое чтение этого показа уже началось. */
let asked = false;
usePolling(async () => {
  // Отказ sudo сам не пройдёт: дальше — только по просьбе пользователя.
  const skip = asked && needsUser(state.value.logins);
  asked = true;
  await Promise.all([store.read(server.id, true), ...(skip ? [] : [store.readLogins(server.id)])]);
}, refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает всё сейчас, мимо расписания. */
function refreshNow(): void {
  if (!state.value.reading) void store.read(server.id, false);
  if (!state.value.readingLogins) void store.readLogins(server.id);
}

/** Открывает форму выбранного пользователя. */
function openForUser(kind: "groups" | "password" | "shell"): void {
  if (user.value) form.value = { kind, user: user.value };
}

/** Спрашивает у сервера, что удалится, и открывает вопрос. */
async function askRemoval(): Promise<void> {
  const plan = user.value && await planRemoval(server.id, user.value);
  if (plan) form.value = { kind: "remove", plan };
}

/** Закрывает или возвращает вход выбранному пользователю. */
function setLock(locked: boolean): void {
  if (user.value) void (locked ? lockUser(server.id, user.value, login.value) : unlockUser(server.id, user.value));
}
</script>

<template>
  <ListFrame scope="users" :title="t('sections.users')" :ready="list !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="failure.detail" :error-title="failure.coded ? t(failure.key, failure.params) : null" :failed-title="t('accounts.failed')" :notice="state.notice" :data-users-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template #actions>
      <AppButton variant="primary" icon="plus" :disabled="state.acting" data-users="add" @click="form = { kind: onUsers ? 'newUser' : 'newGroup' }">{{ t(onUsers ? "accounts.newUser" : "accounts.newGroup") }}</AppButton>
    </template>
    <template #toolbar>
      <AccountsToolbar :tab="state.tab" :query="state.query" :filter="state.filter" @tab="store.show(server.id, { tab: $event })" @search="store.show(server.id, { query: $event })" @filter="store.show(server.id, { filter: $event })" />
    </template>

    <template v-if="list">
      <LoginsGap v-if="onUsers" :logins="state.logins" :error="state.loginsError" :reading="state.readingLogins" @again="store.readLogins(server.id)" />
      <p v-if="!shown" class="muted" role="status" data-users="empty">{{ state.query.trim() ? t("accounts.list.noMatches", { query: state.query.trim() }) : t("accounts.list.none") }}</p>
      <UserTable v-else-if="onUsers" class="table" :users="users" :logins="state.logins" :selected="state.selected.users" @select="store.select(server.id, 'users', $event)" />
      <GroupTable v-else class="table" :groups="groups" :selected="state.selected.groups" @select="store.select(server.id, 'groups', $event)" />
      <!-- Сведения о выбранной записи занимают место подписи: появившись, они не сдвигают строки. -->
      <div class="under">
        <UserDetails v-if="onUsers && user" :user="user" :login="login" :can-change-shell="list.canChangeShell" :acting="state.acting" @groups="openForUser('groups')" @password="openForUser('password')" @shell="openForUser('shell')" @lock="setLock(true)" @unlock="setLock(false)" @remove="askRemoval" @clear="store.select(server.id, 'users', null)" />
        <GroupDetails v-else-if="!onUsers && group" :group="group" :acting="state.acting" @remove="removeGroup(server.id, group)" @clear="store.select(server.id, 'groups', null)" />
        <p v-else-if="shown" class="muted" data-users="foot">{{ t("accounts.list.shown", { shown: format.number(shown), total: format.number(total) }) }}</p>
      </div>

      <NewUserDialog v-if="form?.kind === 'newUser'" :server-id="server.id" :list="list" @close="form = null" />
      <NewGroupDialog v-else-if="form?.kind === 'newGroup'" :server-id="server.id" @close="form = null" />
      <GroupsDialog v-else-if="form?.kind === 'groups'" :server-id="server.id" :user="form.user" :groups="list.groups" @close="form = null" />
      <PasswordDialog v-else-if="form?.kind === 'password'" :server-id="server.id" :user="form.user" :effect="passwordEffect(loginOf(form.user, state.logins))" @close="form = null" />
      <ShellDialog v-else-if="form?.kind === 'shell'" :server-id="server.id" :user="form.user" :own="form.user.name === list.active" :shells="list.shells" @close="form = null" />
      <RemoveUserDialog v-else-if="form?.kind === 'remove'" :server-id="server.id" :plan="form.plan" @close="form = null" />
    </template>
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  /* Шапка и две строки видны всегда: сведения таблицу не вытесняют. */
  .table {
    flex: 0 1 auto;
    min-height: 108px;
  }

  .under {
    display: flex;
    flex: 0 1 auto;
    min-height: 80px;
    container: users-under / inline-size;
  }
}
</style>
