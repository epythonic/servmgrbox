<!--
  Экран «Процессы» одного сервера: что нагружает его сейчас, поиск, сведения о
  процессе и его завершение. Пока экран на странице и окно видно, список
  перечитывается сам; неудачное чтение показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { capabilitiesOf } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import { missingRequirement, type SectionId, type SectionTarget } from "@/shared/sections";
import ListFrame from "@/shared/ui/ListFrame.vue";
import { endProcess } from "./actions";
import { refreshPeriodMs, visibleRows } from "./processes";
import ProcessDetails from "./ProcessDetails.vue";
import ProcessesSummary from "./ProcessesSummary.vue";
import ProcessesToolbar from "./ProcessesToolbar.vue";
import ProcessTable from "./ProcessTable.vue";
import { useProcesses } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел; его открывает каркас. */
  open: [section: SectionId, target?: SectionTarget];
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useProcesses();

const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const matching = computed(() => visibleRows(state.value.rows, state.value.query, state.value.kernel, state.value.sorting));
const shown = computed(() => matching.value.slice(0, state.value.shown));
const kernelCount = computed(() => state.value.rows.filter(({ kernel }) => kernel).length);
const selection = computed(() => state.value.selection);
/** Раздел доступен на этом сервере: ссылка на недоступный ни к чему. */
const canOpen = (section: SectionId): boolean => missingRequirement(section, capabilitiesOf(server.id)) === null;

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onBeforeUnmount(() => { store.leave(server.id); });
</script>

<template>
  <ListFrame scope="processes" :title="t('sections.processes')" :ready="list !== null" :incomplete="list?.ownOnly ? t('processes.ownOnly') : null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="errorText(state.error)" :error-title="null" :failed-title="t('processes.failed')" :notice="state.notice" :data-processes-server="server.id" @refresh="store.read(server.id, false)" @dismiss="store.setNotice(server.id, null)">
    <template v-if="list">
      <ProcessesSummary :rows="state.rows" :list="list" />
      <ProcessesToolbar :query="state.query" :sorting="state.sorting" :kernel="state.kernel" :kernel-count="kernelCount" @show="store.show(server.id, $event)" />
      <p v-if="!matching.length" class="muted" role="status" data-processes="empty">{{ state.query.trim() ? t("processes.noMatches", { query: state.query.trim() }) : t("processes.none") }}</p>
      <ProcessTable v-else class="table" :class="{ several: shown.length > 1 }" :rows="shown" :list="list" :selected="selection?.row.key ?? null" :has-more="matching.length > shown.length" @select="store.select(server.id, $event)" @more="store.more(server.id)" />
      <div class="under">
        <ProcessDetails v-if="selection" :selection="selection" :list="list" :rows="state.rows" :acting="state.acting.has(selection.row.key)" :can-open-services="canOpen('services')" :can-open-containers="canOpen('containers')" @end="endProcess(server.id, selection, $event)" @select="store.select(server.id, $event)" @open="(section, target) => emit('open', section, target)" />
        <p v-else-if="matching.length" class="muted" data-processes="foot">{{ t("processes.shown", { shown: format.number(shown.length), total: format.number(matching.length) }) }}</p>
      </div>
    </template>
  </ListFrame>
</template>

<style scoped>
@layer components {
  .muted {
    color: var(--muted);
  }

  .table {
    flex: 0 1 auto;
    min-height: 72px;

    /* Шапка и две строки видны всегда. */
    &.several {
      min-height: 108px;
    }
  }

  .under {
    display: flex;
    flex: none;
    min-height: 24px;
  }
}
</style>
