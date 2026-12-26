<!--
  Экран «Службы» одного сервера: список служб systemd с поиском и отбором,
  действия над выбранной и сведения о ней. Пока экран на странице и окно видно,
  список перечитывается сам; неудачное чтение показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile, ServiceAction } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { usePolling } from "@/shared/lib/polling";
import { isServiceFailure } from "@/shared/lib/service-failure";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import { runAction } from "./actions";
import ServiceActions from "./ServiceActions.vue";
import ServiceDetails from "./ServiceDetails.vue";
import ServicesToolbar from "./ServicesToolbar.vue";
import ServiceTable from "./ServiceTable.vue";
import { useServices } from "./store";
import { countUnits, refreshPeriodMs, visibleUnits } from "./units";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{ open: [section: SectionId, target: SectionTarget] }>();
const { t } = useI18n();
const format = useFormatters();
const store = useServices();

const state = computed(() => store.stateOf(server.id));
const units = computed(() => state.value.units ?? []);
const counts = computed(() => countUnits(units.value));
const visible = computed(() => visibleUnits(units.value, state.value.query, state.value.filter));
const rows = computed(() => visible.value.slice(0, state.value.shown));
const chosen = computed(() => units.value.find((unit) => unit.name === state.value.selected) ?? null);
const noSystemd = computed(() => isServiceFailure(state.value.error) && state.value.error.reason === "noSystemd");

usePolling(() => store.poll(server.id, true), refreshPeriodMs);

onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/**
 * Читает список сейчас, мимо расписания: оно может быть занято чтением
 * сведений и просьбу пропустило бы. Пока идёт чтение списка, просьба не нужна:
 * его ответ и будет свежим.
 */
function refreshNow(): void {
  if (!state.value.reading) void store.poll(server.id, false);
}

/** Выбирает службу и открывает сведения о ней. */
function openDetails(name: string): void {
  store.select(server.id, name);
  store.showDetails(server.id, true);
}

/** Выполняет действие с выбранной службой. */
function act(action: ServiceAction): void {
  if (chosen.value) void runAction(server.id, chosen.value, action);
}

/** Что сказать о пустой таблице: служб нет совсем, нет упавших или ничего не подошло. */
const emptyText = computed(() => {
  if (!units.value.length) return t("services.list.none");
  if (state.value.query.trim()) return t("services.list.noMatches", { query: state.value.query.trim() });
  return t(state.value.filter === "failed" ? "services.list.noFailed" : "services.list.noneOfKind");
});
</script>

<template>
  <div class="services-screen" :data-services-server="server.id">
    <ScreenHeader :title="t('sections.services')">
      <template #actions>
        <span v-if="state.readAt" class="muted" data-services="updated">{{ t("services.updated", { time: format.time(state.readAt) }) }}</span>
        <AppButton icon="refresh" data-services="refresh" @click="refreshNow">{{ t("services.refresh") }}</AppButton>
      </template>
    </ScreenHeader>

    <p v-if="noSystemd" class="muted" role="status" data-services="no-systemd">{{ t("services.failure.noSystemd") }}</p>
    <FailureReason v-else-if="!state.units && state.error" :error="state.error" :title="t('services.failed')" data-services="failed">
      <AppButton icon="refresh" data-services="retry" @click="refreshNow">{{ t("services.retry") }}</AppButton>
    </FailureReason>
    <p v-else-if="!state.units" class="muted" role="status" data-services="reading">{{ t("services.reading") }}</p>

    <template v-else>
      <ServicesToolbar :query="state.query" :filter="state.filter" :counts="counts" @search="store.search(server.id, $event)" @filter="store.setFilter(server.id, $event)" />

      <div v-if="state.error && state.readAt" class="stale" data-services="stale">
        <p role="status">{{ t("services.stale", { time: format.time(state.readAt), seconds: format.number(refreshPeriodMs / 1000) }) }}</p>
        <FailureReason :error="state.error" :title="t('services.staleReason')" />
      </div>
      <p v-if="state.truncated" class="warning" role="status" data-services="truncated">{{ t("services.truncated", { count: format.number(units.length) }) }}</p>
      <div v-if="state.notice" :class="['notice', { failed: state.notice.failed }]" :role="state.notice.failed ? 'alert' : 'status'" data-services="notice">
        <div class="lines"><p v-for="line in state.notice.text" :key="line">{{ line }}</p></div>
        <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-services="dismiss-notice" @click="store.setNotice(server.id, null)" />
      </div>

      <div :class="['body', { covered: state.detailsOpen && chosen }]">
        <div class="list">
          <p v-if="!rows.length" class="muted" role="status" data-services="empty">{{ emptyText }}</p>
          <ServiceTable v-else :units="rows" :selected="state.selected" :has-more="visible.length > rows.length" @select="store.select(server.id, $event)" @details="openDetails" @more="store.more(server.id)" />
          <!-- Действия занимают место подписи под таблицей и той же высоты: появившись, они не сдвигают строки. -->
          <div class="under">
            <ServiceActions v-if="chosen" :unit="chosen" :can-reload="state.profile?.canReload ?? null" :acting="state.acting.has(chosen.name)" @run="act" @details="openDetails(chosen.name)" @clear="store.select(server.id, null)" />
            <p v-else class="muted" data-services="foot">
              {{ rows.length < units.length ? t("services.list.shown", { shown: format.number(rows.length), total: format.number(units.length) }) : t("services.list.total", { count: format.number(units.length) }, units.length) }}
            </p>
          </div>
        </div>
        <ServiceDetails v-if="state.detailsOpen && chosen" :name="chosen.name" :profile="state.profile" :error="state.profileError" @close="store.showDetails(server.id, false)" @follow="emit('open', 'logs', { kind: 'serviceLogs', service: chosen.name })" @retry="store.readProfile(server.id)" />
      </div>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .services-screen {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
    padding: 20px;
    container: services-screen / inline-size;
  }

  .muted {
    color: var(--muted);
  }

  .stale,
  .lines {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .lines {
    flex: 1;
  }

  .warning {
    padding: 8px 12px;
    border-radius: 6px;
    background: var(--warn-soft);
    color: var(--warn);
  }

  .notice {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--info);
    border-radius: 8px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    &.failed {
      border-color: var(--err);
      background: var(--err-soft);
    }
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
    container: services-under / inline-size;
  }

  /* Список под сведениями не виден и недоступен клавиатуре, но место прокрутки помнит. */
  @container services-screen (width < 860px) {
    .covered .list {
      visibility: hidden;
    }
  }
}
</style>
