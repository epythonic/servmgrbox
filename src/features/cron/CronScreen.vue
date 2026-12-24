<!--
  Экран «Cron» одного сервера: задачи пользователя и системных файлов, что из
  них запустится и когда. Пока экран на странице и окно видно, список
  перечитывается сам; неудачное чтение показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { CronAction, CronJob, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { usePolling } from "@/shared/lib/polling";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { failureLines, runAction } from "./actions";
import CronActions from "./CronActions.vue";
import CronJobDialog from "./CronJobDialog.vue";
import CronTable from "./CronTable.vue";
import { countJobs, jobFilters, refreshPeriodMs, serverOffset, visibleJobs, type JobFilter } from "./jobs";
import { useCron } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useCron();

const state = computed(() => store.stateOf(server.id));
const jobs = computed(() => state.value.list?.jobs ?? []);
const counts = computed(() => countJobs(jobs.value));
const visible = computed(() => visibleJobs(jobs.value, state.value.query, state.value.filter));
const chosen = computed(() => jobs.value.find((job) => job.id === state.value.selected) ?? null);
const program = computed(() => state.value.list?.program ?? "other");
const userFailure = computed(() => state.value.list?.userFailure ?? null);
const offset = computed(() => serverOffset(state.value.list?.clock ?? null));
const query = computed({ get: () => state.value.query, set: (value) => { store.search(server.id, value); } });
/** Открытая форма; `job` — изменяемая задача, `null` — новая. */
const form = shallowRef<{ job: CronJob | null } | null>(null);

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает список сейчас, мимо расписания. Пока чтение идёт, просьба не нужна. */
function refreshNow(): void {
  if (!state.value.reading) void store.read(server.id, false);
}

/** Открывает форму задачи; системные задачи не меняются. */
function edit(id: string): void {
  const job = jobs.value.find((item) => item.id === id);
  if (job?.origin.kind === "user" && !state.value.acting.has(id)) form.value = { job };
}

/** Выполняет действие с выбранной задачей. */
function act(action: CronAction): void {
  if (chosen.value) void runAction(server.id, chosen.value, action);
}

/** Своих задач сервер не отдал: сколько их и сколько отключено, неизвестно. */
function incomplete(kind: JobFilter): boolean {
  return userFailure.value !== null && (kind === "user" || kind === "disabled");
}

/** Что сказать о пустой таблице. */
const emptyText = computed(() => {
  if (jobs.value.length && state.value.query.trim()) return t("cron.list.noMatches", { query: state.value.query.trim() });
  if (incomplete(state.value.filter) || (!jobs.value.length && userFailure.value)) return t("cron.userFailed");
  if (state.value.filter === "user") return t("cron.list.noneOwn");
  return t(jobs.value.length ? "cron.list.noneOfKind" : "cron.list.none");
});
</script>

<template>
  <ListFrame scope="cron" :title="t('sections.cron')" :ready="state.list !== null" :incomplete="state.list?.cut.length ? t('cron.cut', { paths: state.list.cut.join(', ') }) : null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="state.error" :error-title="null" :failed-title="t('cron.failed')" :notice="state.notice" :data-cron-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template #actions>
      <AppButton variant="primary" icon="plus" :disabled="userFailure !== null" data-cron="add" @click="form = { job: null }">{{ t("cron.add") }}</AppButton>
    </template>
    <template #toolbar>
      <div class="toolbar">
        <SearchField v-model="query" :label="t('cron.toolbar.search')" data-cron="search" />
        <div class="toolbar" role="group" :aria-label="t('cron.toolbar.filter')">
          <AppButton v-for="kind in jobFilters" :key="kind" :pressed="state.filter === kind" :data-cron-filter="kind" @click="store.setFilter(server.id, kind)">
            <span>{{ t(`cron.toolbar.${kind}`) }}</span><span class="muted">{{ incomplete(kind) ? t("cron.noData") : format.number(counts[kind]) }}</span>
          </AppButton>
        </div>
      </div>
    </template>

    <p v-if="state.list?.daemon === 'absent'" class="warning" role="status" data-cron="not-running">{{ t("cron.notRunning") }}</p>
    <div v-if="userFailure" class="failure" role="alert" data-cron="user-failed">
      <strong>{{ t("cron.userFailed") }}</strong>
      <p v-for="line in failureLines({ kind: 'cronFailed', ...userFailure })" :key="line">{{ line }}</p>
      <p>{{ t("cron.userFailedNote") }}</p>
    </div>
    <p v-if="state.list?.unread.length" class="warning" role="status" data-cron="unread">{{ t("cron.unread", { paths: state.list.unread.join(", ") }) }}</p>

    <p v-if="!visible.length" class="muted" role="status" data-cron="empty">{{ emptyText }}</p>
    <CronTable v-else :jobs="visible" :program="program" :selected="state.selected" @select="store.select(server.id, $event)" @edit="edit" />
    <!-- Сведения о выбранной задаче занимают место подписи: появившись, они не сдвигают строки. -->
    <div class="under">
      <CronActions v-if="chosen" :job="chosen" :program="program" :acting="state.acting.has(chosen.id)" @run="act" @edit="edit(chosen.id)" @clear="store.select(server.id, null)" />
      <p v-else-if="jobs.length" class="muted" data-cron="foot">{{ t("cron.list.shown", { shown: format.number(visible.length), total: format.number(jobs.length) }) }}<template v-if="offset">{{ ` ${t("cron.list.clock", { offset })}` }}</template></p>
    </div>
    <CronJobDialog v-if="form" :server-id="server.id" :job="form.job" :user="server.username" @close="form = null" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .muted {
    color: var(--muted);
  }

  .warning,
  .failure {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }

  .failure {
    display: flex;
    flex-direction: column;
    gap: 4px;
    border: 1px solid var(--err);
    background: var(--err-soft);
    color: var(--text);
    white-space: pre-wrap;

    & strong {
      color: var(--err);
      font-weight: 600;
    }
  }

  .under {
    display: flex;
    flex: none;
    align-items: flex-start;
    min-height: 80px;
    container: cron-under / inline-size;
  }
}
</style>
