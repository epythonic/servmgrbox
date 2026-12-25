<!--
  Экран «Обзор» одного сервера: показатели с графиками, сведения о машине,
  нагрузка, диски и сеть. Пока экран на странице и окно видно, сведения
  перечитываются сами. Всё показанное измерено: чего сервер не сообщил, о том
  сказано «нет данных», а неудачное чтение прежних сведений не стирает.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount } from "vue";
import { useI18n } from "vue-i18n";
import type { ServerProfile } from "@/shared/api/models";
import { capabilitiesOf } from "@/shared/api/sessions";
import { useFormatters } from "@/shared/i18n/format";
import { fullPercent } from "@/shared/lib/file-systems";
import { usePolling } from "@/shared/lib/polling";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import MeterBar from "@/shared/ui/MeterBar.vue";
import ScreenHeader from "@/shared/ui/ScreenHeader.vue";
import SparkLine from "@/shared/ui/SparkLine.vue";
import DisksPanel from "./DisksPanel.vue";
import LoadPanel from "./LoadPanel.vue";
import MachinePanel from "./MachinePanel.vue";
import MetricCard from "./MetricCard.vue";
import { chartSlots, loadShare, pickDisks, refreshPeriodMs, seriesOf } from "./metrics";
import NetworkPanel from "./NetworkPanel.vue";
import { useOverview } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел этого сервера; его открывает каркас. */
  open: [section: SectionId];
}>();
const { t } = useI18n();
const format = useFormatters();
const store = useOverview();

const state = computed(() => store.stateOf(server.id));
const overview = computed(() => state.value?.overview ?? null);
const history = computed(() => state.value?.history ?? []);
const capabilities = computed(() => capabilitiesOf(server.id));

/** Следующее чтение попросил пользователь: оно показывается в строке операций как обычное. */
let asked = false;
const { refresh } = usePolling(() => {
  const background = !asked;
  asked = false;
  return store.read(server.id, background);
}, refreshPeriodMs);

onBeforeUnmount(() => { store.stop(server.id); });

/** Читает сведения сейчас. Пока идёт чтение, просьба не нужна: его ответ и будет свежим. */
function refreshNow(): void {
  if (state.value?.reading) return;
  asked = true;
  refresh();
}

const subtitle = computed(() => [overview.value?.hostname, overview.value?.os].filter(Boolean).join(" · "));
const cores = computed(() => overview.value?.cpu.cores ?? null);
const memory = computed(() => overview.value?.memory ?? null);
const swap = computed(() => overview.value?.swap ?? null);
/** Место на диске, смонтированном в «/»; `null` — сервер его не назвал. */
const rootDisk = computed(() => pickDisks(overview.value?.disks ?? []).root?.space ?? null);
const load = computed(() => overview.value?.loadAverages?.[0] ?? null);
const cpuSeries = computed(() => seriesOf(history.value, "cpu"));
const memorySeries = computed(() => seriesOf(history.value, "memory"));
const loadSeries = computed(() => seriesOf(history.value, "load"));
/** Верх графика нагрузки: число ядер, а если нагрузка была выше — её наибольшее значение. */
const loadMax = computed(() => Math.max(cores.value ?? 1, ...loadSeries.value.map((value) => value ?? 0)));
const share = computed(() => (load.value === null ? null : loadShare(load.value, cores.value)));
</script>

<template>
  <div class="overview" :data-overview-server="server.id">
    <ScreenHeader :title="t('sections.overview')" :subtitle="subtitle">
      <template #actions>
        <span v-if="state?.readAt" class="updated" data-overview="updated">{{ t("overview.updated", { time: format.time(state.readAt) }) }}</span>
        <AppButton icon="refresh" data-overview="refresh" @click="refreshNow">{{ t("overview.refresh") }}</AppButton>
      </template>
    </ScreenHeader>

    <FailureReason v-if="!overview && state?.error" :error="state.error" :title="t('overview.failed')" data-overview="failed">
      <AppButton icon="refresh" data-overview="retry" @click="refreshNow">{{ t("overview.retry") }}</AppButton>
    </FailureReason>
    <p v-else-if="!overview" class="reading" role="status" data-overview="reading">{{ t("overview.reading") }}</p>

    <template v-else>
      <div v-if="state?.error && state.readAt" class="stale" data-overview="stale">
        <p role="status">{{ t("overview.stale", { time: format.time(state.readAt), seconds: format.number(refreshPeriodMs / 1000) }) }}</p>
        <FailureReason :error="state.error" :title="t('overview.staleReason')" />
      </div>

      <div class="cards">
        <MetricCard :title="t('overview.cpu.title')" :value="state?.cpuPercent == null ? null : format.percent(state.cpuPercent)" data-overview="cpu">
          <template #chart><SparkLine :values="cpuSeries" :max="100" :slots="chartSlots(cpuSeries.length)" :label="t('overview.cpu.chart')" /></template>
          <span>{{ cores === null ? t("overview.cpu.noCores") : t("overview.cpu.cores", { count: format.number(cores) }, cores) }}</span>
        </MetricCard>

        <MetricCard :title="t('overview.memory.title')" :value="memory ? format.percent(memory.percent) : null" data-overview="memory">
          <template #chart><SparkLine :values="memorySeries" :max="100" :slots="chartSlots(memorySeries.length)" :label="t('overview.memory.chart')" /></template>
          <template v-if="memory">
            <span>{{ t("overview.usedOf", { used: format.bytes(memory.usedBytes), total: format.bytes(memory.totalBytes) }) }}</span>
            <span>{{ t("overview.memory.available", { free: format.bytes(memory.freeBytes) }) }}</span>
          </template>
          <span data-overview="swap">
            <template v-if="!swap">{{ t("overview.memory.swapUnknown") }}</template>
            <template v-else-if="swap.totalBytes === 0">{{ t("overview.memory.noSwap") }}</template>
            <template v-else>{{ t("overview.memory.swap", { used: format.bytes(swap.usedBytes), total: format.bytes(swap.totalBytes) }) }}</template>
          </span>
        </MetricCard>

        <MetricCard :title="t('overview.disk.title')" :value="rootDisk ? format.percent(rootDisk.percent) : null" data-overview="disk">
          <template v-if="rootDisk" #chart>
            <MeterBar :share="rootDisk.percent / 100" :tone="rootDisk.percent > fullPercent ? 'warn' : 'normal'" :label="t('overview.disk.meter', { mount: '/' })" />
          </template>
          <template v-if="rootDisk">
            <span>{{ t("overview.usedOf", { used: format.bytes(rootDisk.usedBytes), total: format.bytes(rootDisk.totalBytes) }) }}</span>
            <span>{{ t("overview.disk.free", { free: format.bytes(rootDisk.availableBytes) }) }}</span>
            <span v-if="rootDisk.percent > fullPercent" class="warning">{{ t("overview.disk.nearlyFull", { percent: format.percent(fullPercent) }) }}</span>
          </template>
          <span v-else>{{ t("overview.disk.missing") }}</span>
        </MetricCard>

        <MetricCard :title="t('overview.load.title')" :value="load === null ? null : format.fixed(load, 2)" data-overview="load-card">
          <template #chart><SparkLine :values="loadSeries" :max="loadMax" :slots="chartSlots(loadSeries.length)" :label="t('overview.load.chart')" /></template>
          <span>{{ t("overview.load.perMinute") }}</span>
          <span v-if="share !== null">{{ t("overview.load.ofCores", { share: format.percent(share * 100) }) }}</span>
        </MetricCard>
      </div>

      <div class="panels">
        <MachinePanel :overview="overview" :capabilities="capabilities" />
        <LoadPanel :load-averages="overview.loadAverages" :cores="cores" :uptime-seconds="overview.uptimeSeconds" />
        <DisksPanel :disks="overview.disks" @more="emit('open', 'disk')" />
        <NetworkPanel :interfaces="overview.interfaces" @ports="emit('open', 'sockets')" />
      </div>
    </template>
  </div>
</template>

<style scoped>
@layer components {
  .overview {
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 20px;
    container-type: inline-size;
  }

  .updated,
  .reading {
    color: var(--muted);
    font-size: 13px;
  }

  .reading {
    padding: 40px 0;
    text-align: center;
  }

  .stale {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border: 1px solid var(--warn);
    border-radius: 10px;
    background: var(--warn-soft);
  }

  .cards {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 12px;
  }

  .panels {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    align-items: start;
    gap: 12px;
  }

  .warning {
    align-self: flex-start;
    padding: 1px 8px;
    border-radius: 4px;
    background: var(--warn-soft);
    color: var(--warn);
    font-weight: 500;
  }

  @container (width < 900px) {
    .cards {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  @container (width < 620px) {
    .panels {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  @container (width < 420px) {
    .cards {
      grid-template-columns: minmax(0, 1fr);
    }
  }
}
</style>
