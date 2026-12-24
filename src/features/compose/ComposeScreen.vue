<!--
  Экран «Compose» одного сервера: список проектов или страница одного из них.
  Запущенные проекты перечитываются сами; файлы на диске ищутся один раз при
  открытии и по просьбе, и показ запущенных поиска не ждёт.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { readFailure } from "./actions";
import { refreshPeriodMs, visibleProjects } from "./projects";
import ProjectTable from "./ProjectTable.vue";
import ProjectView from "./ProjectView.vue";
import { useCompose } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{ open: [section: SectionId, target?: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useCompose();

const state = computed(() => store.stateOf(server.id));
const failure = computed(() => readFailure(state.value.error));
const rows = computed(() => store.rowsOf(server.id));
const visible = computed(() => visibleProjects(rows.value, state.value.query));
const open = computed(() => store.openRow(server.id));
const query = computed({ get: () => state.value.query, set: (value) => { store.search(server.id, value); } });

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает показанное сейчас, мимо расписания. Пока чтение идёт, просьба не нужна. */
function refreshNow(): void {
  if (!state.value.reading) void store.refresh(server.id, false);
}

/** Открывает страницу проекта. */
function openProject(key: string): void {
  const row = rows.value.find((item) => item.key === key);
  if (row) store.show(server.id, row);
}

/** Что сказать о пустой таблице. */
const emptyText = computed(() => {
  if (rows.value.length) return t("compose.list.noMatches", { query: state.value.query.trim() });
  const roots = state.value.search?.roots.join(", ");
  return roots ? `${t("compose.list.none")} ${t("compose.list.searched", { roots })}` : t("compose.list.none");
});
</script>

<template>
  <ListFrame scope="compose" :title="t('sections.compose')" :ready="state.list !== null" :incomplete="state.list?.truncated ? t('compose.truncated') : null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="failure.error" :error-title="failure.title" :failed-title="t('compose.failed')" :notice="state.notice" :data-compose-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, null)">
    <template v-if="!open" #toolbar>
      <div class="toolbar">
        <SearchField v-model="query" :label="t('compose.toolbar.search')" data-compose="search" />
        <AppButton icon="search" :disabled="state.searching > 0" data-compose="find" @click="store.find(server.id)">{{ t("compose.toolbar.find") }}</AppButton>
        <span v-if="state.searching" class="muted" role="status" data-compose="finding">{{ t("compose.toolbar.finding") }}</span>
      </div>
    </template>

    <p v-if="state.list && state.list.program === null" class="warning" role="status" data-compose="no-program">{{ t("compose.noProgram") }}</p>
    <ProjectView v-if="open" :server-id="server.id" :row="open" @open="(section, target) => emit('open', section, target)" />
    <template v-else>
      <p v-if="state.searchError" class="warning" role="status" data-compose="find-failed">{{ t("compose.toolbar.findFailed", { reason: errorText(state.searchError) }) }}</p>
      <p v-if="state.search?.truncated" class="warning" role="status" data-compose="find-truncated">{{ t("compose.toolbar.findTruncated") }}</p>
      <!-- Пока файлы ищутся, говорить «проектов нет» рано. -->
      <p v-if="!visible.length && (rows.length || !state.searching)" class="muted" role="status" data-compose="empty">{{ emptyText }}</p>
      <template v-else-if="visible.length">
        <ProjectTable :rows="visible" @open="openProject" />
        <p class="muted" data-compose="foot">{{ t("compose.list.shown", { shown: format.number(visible.length), total: format.number(rows.length) }) }}</p>
      </template>
    </template>
  </ListFrame>
</template>

<style scoped>
@layer components {
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }

  .muted {
    color: var(--muted);
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;
  }
}
</style>
