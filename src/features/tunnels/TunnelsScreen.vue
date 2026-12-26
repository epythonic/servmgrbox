<!--
  Экран «Туннели» одного сервера: какие сохранены, можно ли ими пользоваться и
  почему нет. Состояния приходят событиями, поэтому экран ничего не
  перечитывает по расписанию.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile, TunnelConfig } from "@/shared/api/models";
import { useFormatters } from "@/shared/i18n/format";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import SearchField from "@/shared/ui/SearchField.vue";
import { remove, start, stop } from "./actions";
import { useTunnels } from "./store";
import TunnelDetails from "./TunnelDetails.vue";
import TunnelDialog from "./TunnelDialog.vue";
import TunnelTable from "./TunnelTable.vue";
import { draftOf, newDraft, visibleTunnels, type TunnelDraft } from "./tunnels";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useTunnels();

/** Поля открытой формы; `null`, если форма закрыта. */
const form = shallowRef<TunnelDraft | null>(null);
const state = computed(() => store.stateOf(server.id));
const list = computed(() => state.value.list);
const shown = computed(() => visibleTunnels(list.value ?? [], state.value.query));
const chosen = computed(() => list.value?.find(({ id }) => id === state.value.selected) ?? null);
const query = computed({ get: () => state.value.query, set: (value) => { store.show(server.id, { query: value }); } });

onMounted(async () => {
  store.enter(server.id);
  await store.load(server.id);
  // Другой раздел назвал цель: форма открывается с ней, но без согласия ничего не создаётся.
  const target = store.takeProposal(server.id);
  if (target) form.value = newDraft(list.value ?? [], target);
});
onBeforeUnmount(() => { store.leave(server.id); });

/** Открывает форму сохранённого туннеля. */
function edit(tunnel: TunnelConfig): void {
  form.value = draftOf(tunnel);
}
</script>

<template>
  <div class="tunnels" :data-tunnels-server="server.id">
    <ScreenHeader :title="t('sections.tunnels')" :subtitle="t('tunnels.lifetime')">
      <template v-if="list" #actions>
        <AppButton variant="primary" icon="plus" data-tunnels="add" @click="form = newDraft(list, null)">{{ t("tunnels.add") }}</AppButton>
      </template>
    </ScreenHeader>

    <FailureReason v-if="state.error !== null" :error="state.error" :title="t('tunnels.failed')" data-tunnels="failed">
      <AppButton icon="refresh" data-tunnels="retry" @click="store.load(server.id)">{{ t("list.retry") }}</AppButton>
    </FailureReason>
    <div v-if="state.notice" class="notice" role="alert" data-tunnels="notice">
      <div class="lines"><p v-for="line in state.notice.text" :key="line">{{ line }}</p></div>
      <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" data-tunnels="dismiss-notice" @click="store.show(server.id, { notice: null })" />
    </div>

    <template v-if="list">
      <div v-if="!list.length" class="none" data-tunnels="none">
        <p>{{ t("tunnels.none") }}</p>
        <ul><li v-for="kind in (['local', 'socks', 'remote'] as const)" :key="kind"><strong>{{ t(`tunnels.kinds.${kind}.name`) }}</strong> — {{ t(`tunnels.kinds.${kind}.hint`) }}</li></ul>
      </div>
      <template v-else>
        <SearchField v-model="query" class="search" :label="t('tunnels.search')" data-tunnels="search" />
        <p v-if="!shown.length" class="muted" role="status" data-tunnels="empty">{{ t("tunnels.noMatches", { query: query.trim() }) }}</p>
        <TunnelTable v-else class="table" :tunnels="shown" :selected="chosen?.id ?? null" @select="store.show(server.id, { selected: $event })" @edit="edit" />
        <div class="under">
          <TunnelDetails v-if="chosen" :tunnel="chosen" :state="store.tunnelState(chosen.id)" :busy="store.busy.has(chosen.id)" @start="start(chosen)" @stop="stop(chosen)" @edit="edit(chosen)" @remove="remove(chosen)" @clear="store.show(server.id, { selected: null })" />
          <p v-else-if="shown.length" class="muted" data-tunnels="foot">{{ t("tunnels.shown", { shown: format.number(shown.length), total: format.number(list.length) }) }}</p>
        </div>
      </template>
      <TunnelDialog v-if="form" :server="server" :draft="form" :tunnels="list" @close="form = null" />
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .tunnels {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
    padding: 20px;
    overflow: auto;
  }

  .search {
    flex: none;
    align-self: flex-start;
  }

  .table {
    flex: 0 1 auto;
    min-height: 72px;
  }

  .under {
    display: flex;
    flex: none;
    min-height: 24px;
  }

  .none {
    display: flex;
    flex-direction: column;
    gap: 10px;
    max-width: 640px;

    & ul {
      display: flex;
      flex-direction: column;
      gap: 6px;
      color: var(--muted);
    }

    & strong {
      color: var(--text);
      font-weight: 600;
    }
  }

  .notice {
    display: flex;
    flex: none;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 12px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    overflow-wrap: anywhere;
  }

  .lines {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
