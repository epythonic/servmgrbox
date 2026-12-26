<!--
  Экран «Пакеты» одного сервера: обновления, установленные пакеты и поиск в
  репозиториях. Любое изменение начинается с плана сервера. Пока экран на
  странице и окно видно, состояние перечитывается само; неудачное чтение
  показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageChange, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { describePackageFailure } from "@/shared/lib/package-failure";
import { usePolling } from "@/shared/lib/polling";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import { acceptChange, askChange, declineChange, followAwaited, isOccupied, refreshLists } from "./actions";
import PackageDetails from "./PackageDetails.vue";
import { busyPeriodMs, countUpgrades, refreshPeriodMs, rowNamed, rowsOf, shortestQuery } from "./packages";
import PackagesNotes from "./PackagesNotes.vue";
import PackagesSummary from "./PackagesSummary.vue";
import PackagesToolbar from "./PackagesToolbar.vue";
import PackageTable from "./PackageTable.vue";
import PlanDialog from "./PlanDialog.vue";
import { usePackages } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел; его открывает каркас. */
  open: [section: SectionId];
}>();
/** Сколько ждать после нажатия клавиши, прежде чем спросить репозитории. */
const typingPauseMs = 350;
const { t } = useI18n();
const format = useFormatters();
const store = usePackages();

const state = computed(() => store.stateOf(server.id));
const packages = computed(() => state.value.packages);
const query = computed(() => state.value.queries[state.value.tab]);
const rows = computed(() => (packages.value ? rowsOf(packages.value, state.value.tab, query.value, state.value.found) : []));
const shown = computed(() => rows.value.slice(0, state.value.shown));
const chosen = computed(() => (packages.value && state.value.selected !== null ? rowNamed(packages.value, state.value.selected, state.value.found) : null));
const occupied = computed(() => isOccupied(server.id));
const failure = computed(() => describePackageFailure(state.value.error));
const searchFailure = computed(() => describePackageFailure(state.value.searchError));

/** Когда началось последнее чтение: занятый сервер спрашивают чаще спокойного. */
let askedAt = 0;
usePolling(async () => {
  const working = state.value.awaited !== null || packages.value?.work.status === "busy";
  if (!working && Date.now() - askedAt < refreshPeriodMs - busyPeriodMs) return;
  askedAt = Date.now();
  await store.read(server.id, true);
  await followAwaited(server.id);
}, busyPeriodMs);
onMounted(() => {
  store.enter(server.id);
  const proposed = store.takeProposed(server.id);
  if (proposed) ask(proposed);
});

let typing: number | undefined;
watch(() => state.value.queries.repositories, () => {
  window.clearTimeout(typing);
  typing = window.setTimeout(() => { void store.findInRepositories(server.id); }, typingPauseMs);
});
onBeforeUnmount(() => {
  window.clearTimeout(typing);
  store.leave(server.id);
});

/** Перечитывает состояние сейчас, мимо расписания. */
async function refreshNow(): Promise<void> {
  if (state.value.reading) return;
  await store.read(server.id, false);
  await followAwaited(server.id);
}

/** Просит план изменения. */
function ask(change: PackageChange): void {
  void askChange(server.id, change);
}

/** Что сказать о пустом списке; `null`, если говорить нечего. */
const emptyText = computed(() => {
  const { tab, foundFor, searchError } = state.value;
  const typed = query.value.trim();
  if (rows.value.length) return null;
  if (tab === "repositories") {
    if (typed.length < shortestQuery) return t("packages.search.hint");
    if (searchError) return null;
    // Пока нет ответа именно на этот запрос, о нём ещё ничего не известно.
    return t(foundFor === typed ? "packages.list.noMatches" : "packages.search.searching", { query: typed });
  }
  if (typed) return t("packages.list.noMatches", { query: typed });
  if (tab === "installed") return t("packages.list.none");
  return t(packages.value?.upgradesKnown ? "packages.list.noUpgrades" : "packages.list.upgradesUnknown");
});
</script>

<template>
  <ListFrame scope="packages" :title="t('sections.packages')" :ready="packages !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="failure.detail" :error-title="failure.coded ? t(failure.key, failure.params) : null" :failed-title="t('packages.failed')" :notice="state.notice" :data-packages-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template v-if="packages">
      <PackagesSummary :packages="packages" :occupied="occupied" @refresh-lists="refreshLists(server.id)" @upgrade-all="ask({ kind: 'upgradeAll' })" />
      <PackagesNotes :packages="packages" :awaited="state.awaited" :occupied="occupied" :planning="state.planning" @finish="ask({ kind: 'finish' })" @maintenance="emit('open', 'maintenance')" />
      <PackagesToolbar :tab="state.tab" :query="query" :upgrades="countUpgrades(packages).all" @tab="store.setTab(server.id, $event)" @search="store.search(server.id, $event)" />

      <FailureReason v-if="state.tab === 'repositories' && state.searchError" :error="searchFailure.detail" :title="searchFailure.coded ? t(searchFailure.key, searchFailure.params) : t('packages.search.failed')" data-packages="search-failed">
        <AppButton icon="refresh" data-packages="search-again" @click="store.findInRepositories(server.id)">{{ t("list.retry") }}</AppButton>
      </FailureReason>
      <p v-else-if="emptyText" class="muted" role="status" data-packages="empty">{{ emptyText }}</p>
      <PackageTable v-if="shown.length" class="table" :rows="shown" :tab="state.tab" :selected="state.selected" :has-more="rows.length > shown.length" @select="store.select(server.id, $event)" @more="store.more(server.id)" />
      <!-- Сведения отнимают место у низа таблицы; выбранную строку таблица сама возвращает на вид. -->
      <div class="under">
        <PackageDetails v-if="chosen" :row="chosen" :details="state.details" :error="state.detailsError" :occupied="occupied" @change="ask" @clear="store.select(server.id, null)" />
        <p v-else-if="state.tab === 'repositories' && state.found?.more" class="muted" data-packages="found-more">{{ t("packages.search.more", { count: format.number(rows.length) }) }}</p>
        <p v-else-if="rows.length" class="muted" data-packages="foot">{{ t("packages.list.shown", { shown: format.number(shown.length), total: format.number(rows.length) }) }}</p>
      </div>
    </template>
    <PlanDialog v-if="state.question" :change="state.question.change" :plan="state.question.plan" :changed="state.question.changed" @accept="acceptChange(server.id)" @close="declineChange(server.id)" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  /* Шапка и две строки видны всегда. */
  .table {
    flex: 0 1 auto;
    min-height: 108px;
  }

  .under {
    display: flex;
    flex: none;
    min-height: 24px;
  }
}
</style>
