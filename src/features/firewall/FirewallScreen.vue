<!--
  Экран «Файрвол» одного сервера: включён ли UFW или firewalld, его правила и
  порт SSH-соединения. Пока экран на странице и окно видно, состояние
  перечитывается само; неудачное чтение показанного не стирает. Неизвестное
  состояние названо неизвестным, а не выключенным.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { capabilitiesOf } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { describeFirewallFailure } from "@/shared/lib/firewall-failure";
import { usePolling } from "@/shared/lib/polling";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { disableFirewall, enableFirewall, removeRule } from "./actions";
import FirewallSummary from "./FirewallSummary.vue";
import RuleDetails from "./RuleDetails.vue";
import RuleDialog from "./RuleDialog.vue";
import RuleTable from "./RuleTable.vue";
import { installedNames, needsUser, refreshPeriodMs, visibleRules } from "./rules";
import { knownFirewall, useFirewall } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useFirewall();

const state = computed(() => store.stateOf(server.id));
const found = computed(() => state.value.found);
const firewall = computed(() => knownFirewall(state.value));
const rules = computed(() => firewall.value?.rules ?? []);
const visible = computed(() => visibleRules(rules.value, state.value.query));
const chosen = computed(() => rules.value.find((rule) => rule.id === state.value.selected) ?? null);
const query = computed({ get: () => state.value.query, set: (value) => { store.search(server.id, value); } });
const failure = computed(() => describeFirewallFailure(state.value.error));
const docker = computed(() => capabilitiesOf(server.id)?.docker ?? false);
const adding = ref(false);

/** Первое чтение этого показа уже началось. */
let asked = false;
usePolling(async () => {
  // Отказ sudo сам не пройдёт: дальше — только по просьбе пользователя.
  if (asked && needsUser(state.value.found)) return;
  asked = true;
  await store.read(server.id, true);
}, refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает состояние сейчас, мимо расписания. */
function refreshNow(): void {
  if (!state.value.reading) void store.read(server.id, false);
}

/** Включает или выключает файрвол после вопроса. */
function togglePower(): void {
  void (firewall.value?.enabled ? disableFirewall : enableFirewall)(server.id);
}

/** Удаляет выбранное правило после вопроса. */
function remove(): void {
  if (chosen.value) void removeRule(server.id, chosen.value);
}
</script>

<template>
  <ListFrame scope="firewall" :title="t('sections.firewall')" :ready="found !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="failure.detail" :error-title="failure.coded ? t(failure.key, failure.params) : null" :failed-title="t('firewall.failed')" :notice="state.notice" :data-firewall-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template #actions>
      <template v-if="firewall">
        <AppButton :disabled="state.acting" data-firewall="power" @click="togglePower">{{ t(firewall.enabled ? "firewall.disable" : "firewall.enable") }}</AppButton>
        <AppButton variant="primary" icon="plus" :disabled="state.acting" data-firewall="add" @click="adding = true">{{ t("firewall.add") }}</AppButton>
      </template>
    </template>
    <template #toolbar>
      <div v-if="rules.length" class="toolbar"><SearchField v-model="query" :label="t('firewall.search')" data-firewall="search" /></div>
    </template>

    <p v-if="found?.status === 'absent'" class="muted" role="status" data-firewall="absent">{{ t("firewall.absent") }}</p>
    <div v-else-if="found?.status === 'unknown'" class="unknown" role="status" data-firewall="unknown">
      <strong>{{ t("firewall.unknown.title", { name: installedNames(found.installed) }) }}</strong>
      <p>{{ t(`firewall.unknown.${found.reason}`) }} {{ t("firewall.unknown.note") }}</p>
      <p v-if="needsUser(found)" data-firewall="unknown-again">{{ t("firewall.unknown.again") }}</p>
      <p v-if="found.detail" class="detail">{{ t("operations.serverMessage") }}: {{ found.detail }}</p>
    </div>
    <template v-else-if="firewall">
      <FirewallSummary :firewall="firewall" :docker="docker" />
      <p v-if="!visible.length" class="muted" role="status" data-firewall="empty">{{ rules.length ? t("firewall.list.noMatches", { query: state.query.trim() }) : t("firewall.list.none") }}</p>
      <RuleTable v-else class="table" :rules="visible" :selected="state.selected" @select="store.select(server.id, $event)" />
      <!-- Сведения о выбранном правиле занимают место подписи: появившись, они не сдвигают строки. -->
      <div class="under">
        <RuleDetails v-if="chosen" :rule="chosen" :acting="state.acting" @remove="remove" @clear="store.select(server.id, null)" />
        <p v-else-if="rules.length" class="muted" data-firewall="foot">{{ t("firewall.list.shown", { shown: format.number(visible.length), total: format.number(rules.length) }) }}</p>
      </div>
    </template>
    <RuleDialog v-if="adding" :server-id="server.id" :enabled="firewall?.enabled ?? false" @close="adding = false" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .toolbar {
    display: flex;
    flex: none;
  }

  .unknown {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;

    & strong {
      font-weight: 600;
    }
  }

  .detail {
    color: var(--text);
    white-space: pre-wrap;
  }

  /* Шапка и две строки видны всегда: сводка и сведения таблицу не вытесняют. */
  .table {
    flex: 0 1 auto;
    min-height: 108px;
  }

  .under {
    display: flex;
    flex: 0 1 auto;
    min-height: 80px;
    container: firewall-under / inline-size;
  }
}
</style>
