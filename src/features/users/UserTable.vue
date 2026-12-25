<!-- Таблица пользователей: кто это и может ли войти. -->
<script setup lang="ts">
import { computed } from "vue";
import { useI18n } from "vue-i18n";
import type { AccountLogins, AccountUser } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import RecordTable, { type RecordColumn } from "@/shared/ui/RecordTable.vue";
import { groupsOf, loginNote, loginOf, loginWord, type LoginWord } from "./accounts";

const { logins } = defineProps<{ users: readonly AccountUser[]; logins: AccountLogins | null; selected: string | null }>();
const emit = defineEmits<{ select: [name: string] }>();
const { t } = useI18n();
const format = useFormatters();

const columns = computed((): RecordColumn[] => [
  { key: "login", label: t("accounts.columns.login") },
  { key: "uid", label: t("accounts.columns.uid"), spare: 1 },
  { key: "groups", label: t("accounts.columns.groups") },
  { key: "lastLogin", label: t("accounts.columns.lastLogin"), spare: 2 },
  { key: "home", label: t("accounts.columns.home"), spare: 3 },
]);

/** Цвет слова о входе. Закрытый вход — не беда, а беда — пустой пароль. */
const tones: Partial<Record<LoginWord, string>> = { open: "good", keyOnly: "good", noPassword: "bad" };

/** Слово о входе, его цвет и объяснение. */
function loginCell(user: AccountUser): { word: string; tone: string; note: string } {
  const login = loginOf(user, logins);
  const word = loginWord(user, login);
  return { word: t(`accounts.login.${word}`), tone: tones[word] ?? "muted", note: loginNote(user, login) };
}

/** Последний вход коротко: время или почему его нет. */
function lastLogin({ lastLogin: found }: AccountUser): string {
  return found.status === "known" ? format.dateTime(Date.parse(found.at)) : t(`accounts.lastLogin.${found.status}`);
}
</script>

<template>
  <RecordTable scope="users" :name-label="t('accounts.columns.user')" :columns="columns" :rows="users" :key-of="(user) => user.name" :name-of="(user) => user.name" :selected="selected" :has-more="false" @select="emit('select', $event)">
    <template #name="{ row }">
      <span v-if="row.protection === 'active'" class="badge" data-users="you">{{ t("accounts.badge.active") }}</span>
      <span v-if="!row.local" class="badge" data-users="network">{{ t("accounts.badge.network") }}</span>
    </template>
    <template #cell="{ row, column }">
      <template v-if="column === 'login'"><span v-for="cell in [loginCell(row)]" :key="cell.word" :class="cell.tone" :title="cell.note">{{ cell.word }}</span></template>
      <span v-else-if="column === 'uid'" class="muted">{{ row.uid }}</span>
      <span v-else-if="column === 'groups'" :title="groupsOf(row).join(', ')">{{ groupsOf(row).join(", ") || "—" }}</span>
      <span v-else-if="column === 'lastLogin'" class="muted">{{ lastLogin(row) }}</span>
      <span v-else class="muted" :title="row.home">{{ row.home || "—" }}</span>
    </template>
  </RecordTable>
</template>

<style scoped>
@layer components {
  .badge {
    flex: none;
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--sel);
    color: var(--text);
    font-size: 12px;
  }

  .bad {
    color: var(--err);
  }

  .muted {
    color: var(--muted);
  }
}
</style>
