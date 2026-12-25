<!--
  Экран «Порты и соединения» одного сервера: что открыто, на каких адресах, чьё
  это и кто подключён. Пока экран на странице и окно видно, порты
  перечитываются сами; неудачное чтение показанного не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import { capabilitiesOf } from "@/shared/api/sessions";
import type { ServerProfile } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import { missingRequirement, type SectionId, type SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import PeerTable from "./PeerTable.vue";
import PortDetails from "./PortDetails.vue";
import PortTable from "./PortTable.vue";
import ProgramsGap from "./ProgramsGap.vue";
import { knowledgeOf, refreshPeriodMs, rowNamed, rowsOf, titleOfKey, unlisted, visiblePeers, visibleRows } from "./sockets";
import SocketsSummary from "./SocketsSummary.vue";
import SocketsToolbar from "./SocketsToolbar.vue";
import { useSockets } from "./store";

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
const store = useSockets();

const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const knowledge = computed(() => list.value && knowledgeOf(list.value, state.value.programs, state.value.asked, {
  denied: state.value.denied !== null, failed: state.value.programsError !== null, reading: state.value.readingPrograms,
}));
const rows = computed(() => (list.value && knowledge.value ? rowsOf(list.value, knowledge.value) : []));
const query = computed(() => state.value.queries[state.value.tab]);
const matching = computed(() => visibleRows(rows.value, query.value, state.value.wideOnly));
const shown = computed(() => matching.value.slice(0, state.value.shown));
const outgoing = computed(() => visiblePeers(list.value?.outgoing ?? [], query.value));
const chosen = computed(() => (state.value.selected === null ? null : rowNamed(rows.value, state.value.selected)));
/** Раздел доступен на этом сервере: ссылка на недоступный ни к чему. */
const canOpen = (section: SectionId): boolean => missingRequirement(section, capabilitiesOf(server.id)) === null;

usePolling(() => store.poll(server.id), refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Что сказать о пустом списке; `null`, если говорить нечего. */
const emptyText = computed(() => {
  const onPorts = state.value.tab === "ports";
  if (onPorts ? matching.value.length : outgoing.value.length) return null;
  if (query.value.trim()) return t("sockets.list.noMatches", { query: query.value.trim() });
  if (!onPorts) return t("sockets.list.noOutgoing");
  return t(rows.value.length ? "sockets.list.noWide" : "sockets.list.noPorts");
});
</script>

<template>
  <ListFrame scope="sockets" :title="t('sections.sockets')" :ready="list !== null" :incomplete="null" :read-at="state.readAt" :period-ms="refreshPeriodMs" :failed="state.error !== null" :error="errorText(state.error)" :error-title="null" :failed-title="t('sockets.failed')" :notice="null" :data-sockets-server="server.id" @refresh="store.refresh(server.id)">
    <template v-if="list">
      <SocketsSummary :rows="rows" :list="list" @firewall="emit('open', 'firewall')" />
      <ProgramsGap :denied="state.denied" :error="state.programsError" :reading="state.readingPrograms" @again="store.readPrograms(server.id)" />
      <SocketsToolbar :tab="state.tab" :query="query" :wide-only="state.wideOnly" @tab="store.show(server.id, { tab: $event })" @wide-only="store.show(server.id, { wideOnly: $event })" @search="store.search(server.id, $event)" />

      <p v-if="emptyText" class="muted" role="status" data-sockets="empty">{{ emptyText }}</p>
      <template v-if="state.tab === 'ports'">
        <PortTable v-if="shown.length" class="table" :class="{ several: shown.length > 1 }" :rows="shown" :ssh-port="list.sshPort" :selected="chosen?.key ?? null" :has-more="matching.length > shown.length" @select="store.select(server.id, $event)" @more="store.more(server.id)" />
        <div class="under">
          <PortDetails v-if="chosen" :row="chosen" :ssh-port="list.sshPort" :programs-at="state.programsAt" :can-open-services="canOpen('services')" :can-open-containers="canOpen('containers')" @open="(section, target) => emit('open', section, target)" @clear="store.select(server.id, null)" />
          <p v-else-if="state.selected !== null" class="closed" role="status" data-sockets="closed">
            {{ t("sockets.closed", { port: titleOfKey(state.selected) }) }}
            <AppButton variant="quiet" icon="close" :label="t('sockets.details.clear')" data-sockets="clear" @click="store.select(server.id, null)" />
          </p>
          <p v-else-if="matching.length" class="muted" data-sockets="foot">{{ t("sockets.list.shown", { shown: format.number(shown.length), total: format.number(rows.length) }) }}</p>
        </div>
      </template>
      <PeerTable v-else-if="outgoing.length" class="table" :peers="outgoing" :rest="query.trim() ? 0 : unlisted(list.outgoingTotal, list.outgoing)" data-sockets="outgoing" />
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

  .closed {
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 12px;
    border-radius: 6px;
    background: var(--info-soft);
  }
}
</style>
