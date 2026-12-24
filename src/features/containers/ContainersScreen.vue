<!--
  Экран «Контейнеры» одного сервера: список с поиском и отбором, действия над
  выбранным, сведения о нём и создание нового. Пока экран на странице и окно
  видно, список перечитывается сам; нагрузка приходит отдельно и реже.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { ContainerAction, ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { usePolling } from "@/shared/lib/polling";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import { prepareTerminal, readFailure, runAction } from "./actions";
import ContainerActions from "./ContainerActions.vue";
import ContainerDetails from "./ContainerDetails.vue";
import { countContainers, refreshPeriodMs, visibleContainers } from "./containers";
import ContainersToolbar from "./ContainersToolbar.vue";
import ContainerTable from "./ContainerTable.vue";
import CreateContainerDialog from "./CreateContainerDialog.vue";
import DescriptionDialog from "./DescriptionDialog.vue";
import { useContainers } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{ open: [section: SectionId, target?: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useContainers();

const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.lists.containers);
const items = computed(() => list.value.items ?? []);
const failure = computed(() => readFailure(list.value.error));
const visible = computed(() => visibleContainers(items.value, list.value.query, state.value.filter));
const rows = computed(() => visible.value.slice(0, list.value.shown));
const chosen = computed(() => items.value.find((item) => item.id === list.value.selected) ?? null);
/** Открыто ли окно нового контейнера. */
const creating = ref(false);
/**
 * Имя контейнера, чьё описание открыто. В описании лежат пароли, поэтому оно
 * принадлежит тому, о чём спросили, а не тому, что выбрано сейчас.
 */
const described = ref<string | null>(null);
let onPage = false;

usePolling(() => store.poll(server.id, "containers", true), refreshPeriodMs);
onMounted(() => { onPage = true; store.enter(server.id, "containers"); });
onBeforeUnmount(() => { onPage = false; store.leave(server.id, "containers"); });

/** Читает список сейчас, мимо расписания. Пока чтение идёт, просьба не нужна. */
function refreshNow(): void {
  if (!list.value.reading) void store.poll(server.id, "containers", false);
}

/** Выбирает контейнер и открывает сведения о нём. */
function openDetails(id: string): void {
  store.select(server.id, "containers", id);
  store.showDetails(server.id, true);
}

/** Выполняет действие с выбранным контейнером. */
function act(action: ContainerAction): void {
  if (chosen.value) void runAction(server.id, chosen.value, action);
}

/** Открывает терминал внутри контейнера, если к этому времени с экрана не ушли. */
async function openTerminal(): Promise<void> {
  if (!chosen.value) return;
  const target = await prepareTerminal(server.id, chosen.value);
  if (target && onPage) emit("open", "terminal", target);
}

/** Что сказать о пустой таблице. */
const emptyText = computed(() => {
  if (!items.value.length) return t("containers.list.none");
  const query = list.value.query.trim();
  return query ? t("containers.list.noMatches", { query }) : t("containers.list.noneOfKind");
});
</script>

<template>
  <ListFrame scope="containers" :title="t('sections.containers')" :ready="list.items !== null" :incomplete="list.truncated ? t('containers.truncated', { count: format.number(items.length) }) : null" :read-at="list.readAt" :period-ms="refreshPeriodMs" :failed="list.error !== null" :error="failure.error" :error-title="failure.title" :failed-title="t('containers.failed')" :notice="list.notice" :data-containers-server="server.id" @refresh="refreshNow" @dismiss="store.setNotice(server.id, 'containers', null)">
    <template #actions>
      <AppButton variant="primary" icon="plus" data-containers="create" @click="creating = true">{{ t("containers.actions.create") }}</AppButton>
    </template>
    <template #toolbar>
      <ContainersToolbar :query="list.query" :filter="state.filter" :counts="countContainers(items)" @search="store.search(server.id, 'containers', $event)" @filter="store.setFilter(server.id, $event)" />
    </template>

    <div :class="['body', { covered: state.detailsOpen && chosen }]">
      <div class="list">
        <p v-if="!rows.length" class="muted" role="status" data-containers="empty">{{ emptyText }}</p>
        <ContainerTable v-else :containers="rows" :load="state.load" :selected="list.selected" :has-more="visible.length > rows.length" @select="store.select(server.id, 'containers', $event)" @details="openDetails" @more="store.more(server.id, 'containers')" />
        <!-- Действия занимают место подписи под таблицей и той же высоты: появившись, они не сдвигают строки. -->
        <div class="under">
          <ContainerActions v-if="chosen" :container="chosen" :acting="state.acting.has(chosen.id)" @run="act" @terminal="openTerminal" @logs="emit('open', 'logs', { kind: 'logs', container: chosen.name })" @details="openDetails(chosen.id)" @clear="store.select(server.id, 'containers', null)" />
          <p v-else class="muted" data-containers="foot">{{ t("containers.list.shown", { shown: format.number(rows.length), total: format.number(items.length) }) }}</p>
        </div>
      </div>
      <ContainerDetails v-if="state.detailsOpen && chosen" :name="chosen.name" :profile="state.profile" :error="state.profileError" @close="store.showDetails(server.id, false)" @retry="store.readProfile(server.id)" @describe="described = chosen.name" />
    </div>

    <CreateContainerDialog v-if="creating" :server-id="server.id" @close="creating = false" />
    <DescriptionDialog v-if="described !== null" :server-id="server.id" kind="container" :name="described" @close="described = null" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .body {
    position: relative;
    display: flex;
    flex: 1;
    gap: 12px;
    min-height: 0;
  }

  .list {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
    min-height: 0;
  }

  .under {
    display: flex;
    flex: none;
    align-items: center;
    min-height: 48px;
    container: containers-under / inline-size;
  }

  /* Список под сведениями не виден и недоступен клавиатуре, но место прокрутки помнит. */
  @container list-screen (width < 860px) {
    .covered .list {
      visibility: hidden;
    }
  }
}
</style>
