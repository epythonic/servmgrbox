<!--
  Экран «SSH-ключи» одного сервера: кто может войти под подключённым
  пользователем, пустит ли каждый ключ и что мешает всем сразу. Пока экран на
  странице и окно видно, список перечитывается сам; неудачное чтение
  показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describeKeyFailure } from "@/shared/lib/key-failure";
import { usePolling } from "@/shared/lib/polling";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { removeKey } from "./actions";
import AddKeyDialog from "./AddKeyDialog.vue";
import KeyDetails from "./KeyDetails.vue";
import KeyTable from "./KeyTable.vue";
import KeyWarnings from "./KeyWarnings.vue";
import { placeOf, refreshPeriodMs, visibleKeys } from "./keys";
import { knownSettings, useKeys } from "./store";
import { useKeySwitch } from "./switch-store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{ open: [section: SectionId, target?: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useKeys();
const keySwitch = useKeySwitch();

const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const keys = computed(() => list.value?.keys ?? []);
const settings = computed(() => knownSettings(state.value));
const visible = computed(() => visibleKeys(keys.value, state.value.query));
const chosen = computed(() => keys.value.find((key) => key.id === state.value.selected) ?? null);
const query = computed({ get: () => state.value.query, set: (value) => { store.search(server.id, value); } });
const failure = computed(() => describeKeyFailure(state.value.error));
const adding = ref(false);

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onMounted(() => {
  store.enter(server.id);
  // Настройки одного сеанса читаются один раз; снова — по просьбе.
  if (state.value.settings === null) void store.readSettings(server.id);
});
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает список и настройки сейчас, мимо расписания. */
function refreshNow(): void {
  if (!state.value.reading) void store.read(server.id, false);
  void store.readSettings(server.id);
}

/** Удаляет выбранный ключ после вопроса. */
function remove(): void {
  if (chosen.value) void removeKey(server.id, chosen.value);
}

/** Подпись под таблицей: сколько показано и чего в ней нет. */
const foot = computed(() => {
  if (!list.value) return [];
  const { hidden, otherLines } = list.value;
  return [
    ...(keys.value.length ? [t("keys.list.shown", { shown: format.number(visible.value.length), total: format.number(keys.value.length) })] : []),
    ...(otherLines ? [t("keys.list.otherLines", { count: format.number(otherLines) }, otherLines)] : []),
  ].concat(hidden ? [t("keys.list.hidden", { count: format.number(hidden) })] : []);
});
</script>

<template>
  <ListFrame scope="keys" :title="t('sections.ssh-keys')" :ready="list !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="failure.detail" :error-title="failure.coded ? t(failure.key, failure.params) : null" :failed-title="t('keys.failed')" :notice="state.notice" :data-keys-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template #actions>
      <AppButton variant="primary" icon="plus" data-keys="add" @click="adding = true">{{ t("keys.add") }}</AppButton>
    </template>
    <template #toolbar>
      <div class="toolbar"><SearchField v-model="query" :label="t('keys.search')" data-keys="search" /></div>
    </template>

    <div v-if="server.authMethod === 'password'" class="offer" data-keys="offer">
      <p>{{ t("keys.switch.offer") }}</p>
      <AppButton icon="key" data-keys="switch" @click="keySwitch.open(server.id)">{{ t("keys.switch.title") }}</AppButton>
    </div>
    <KeyWarnings v-if="list" :list="list" :settings="state.settings" :reading="state.readingSettings" @again="store.readSettings(server.id)" @folder="emit('open', 'files', { kind: 'folder', ...placeOf($event) })" />

    <p v-if="!visible.length" class="muted" role="status" data-keys="empty">{{ keys.length ? t("keys.list.noMatches", { query: state.query.trim() }) : t("keys.list.none") }}</p>
    <KeyTable v-else class="table" :keys="visible" :obstacle="list?.obstacle ?? null" :settings="settings" :selected="state.selected" @select="store.select(server.id, $event)" />
    <!-- Сведения о выбранном ключе занимают место подписи: появившись, они не сдвигают строки. -->
    <div class="under">
      <KeyDetails v-if="chosen" :item="chosen" :acting="state.acting.has(chosen.id)" @remove="remove" @clear="store.select(server.id, null)" />
      <p v-else-if="foot.length" class="muted" data-keys="foot">{{ foot.join(" ") }}</p>
    </div>
    <AddKeyDialog v-if="adding" :server-id="server.id" @close="adding = false" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .offer {
    display: flex;
    flex: none;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px 16px;
    padding: 8px 12px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--panel);
  }

  .toolbar {
    display: flex;
    flex: none;
  }

  /* Шапка и две строки видны всегда: сведения и предупреждения таблицу не вытесняют. */
  .table {
    flex: 0 1 auto;
    min-height: 108px;
  }

  .under {
    display: flex;
    flex: 0 1 auto;
    min-height: 80px;
    container: keys-under / inline-size;
  }
}
</style>
