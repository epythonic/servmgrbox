<!--
  Экран «Обслуживание» одного сервера: перезагрузка и выключение, нужна ли
  перезагрузка и готовые очистки. Состояние перечитывается само; размеры для
  очистки и проверка доступа — только по просьбе.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import type { PowerKind, ServerProfile } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import { rebootText } from "@/shared/lib/reboot-need";
import type { SectionId } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import AwayPanel from "./AwayPanel.vue";
import CleanupPanel from "./CleanupPanel.vue";
import { refreshPeriodMs } from "./maintenance";
import PowerDialog from "./PowerDialog.vue";
import PowerPanel from "./PowerPanel.vue";
import { usePower } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел; его открывает каркас. */
  open: [section: SectionId];
}>();
const { t } = useI18n();
const store = usePower();

const view = computed(() => store.viewOf(server.id));
const power = computed(() => view.value.power);
const reboot = computed(() => (power.value ? rebootText(power.value.reboot) : null));
/** О чём сейчас спрашивает окно; `null` — окна нет. */
const asking = ref<PowerKind | null>(null);

/** Загрузка сервера, о которой говорит экран; пусто, пока сервера нет. */
const boot = computed(() => (power.value && !view.value.departure ? `${power.value.boot.bootId} ${power.value.boot.initStarted}` : ""));
// Сервер ушёл или загрузился заново: и вопрос, и проверка доступа были о прежней загрузке.
watch(boot, () => { asking.value = null; });

/** Открывает вопрос и сразу проверяет, вернётся ли доступ. */
function ask(kind: PowerKind): void {
  asking.value = kind;
  void store.readForecast(server.id);
}

/** Отправляет то, на что согласился пользователь. */
function submit(minutes: number | null, accessLossAccepted: boolean): void {
  const kind = asking.value;
  asking.value = null;
  if (kind) void store.change(server.id, { kind, minutes, accessLossAccepted });
}

/** Перечитывает состояние сейчас; ушедший сервер вместо этого проверяется. */
function refresh(): void {
  if (view.value.departure) void store.check(server.id);
  else void store.read(server.id, false);
}

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onBeforeUnmount(() => { store.leave(server.id); });
</script>

<template>
  <ListFrame scope="maintenance" :title="t('sections.maintenance')" :ready="power !== null || view.departure !== null" :incomplete="null" :read-at="view.readAt" :period-ms="refreshPeriodMs" :failed="view.error !== null" :error="errorText(view.error)" :error-title="null" :failed-title="t('maintenance.failed')" :notice="view.notice" :data-maintenance-server="server.id" @refresh="refresh" @dismiss="store.setNotice(server.id, null)">
    <div class="body" data-maintenance="body">
      <AwayPanel v-if="view.departure" :departure="view.departure" @stop="store.stopWaiting(server.id)" @wait="store.waitForReturn(server.id)" @check="store.check(server.id)" @back="store.comeBack(server.id)" />
      <template v-else-if="power && reboot && view.readAt">
        <div :class="['need', { warn: power.reboot.state === 'needed' }]" role="status" data-maintenance="reboot-need">{{ t(`rebootNeed.${reboot.key}`, reboot.params) }}</div>
        <PowerPanel :power="power" :read-at="view.readAt" :acting="view.acting" @ask="ask" @cancel="store.cancelPlan(server.id, $event)" />
        <CleanupPanel :server-id="server.id" @disk="emit('open', 'disk')" />
        <div class="elsewhere" data-maintenance="elsewhere">
          <p>{{ t("maintenance.elsewhere") }}</p>
          <AppButton data-maintenance="to-services" @click="emit('open', 'services')">{{ t("maintenance.toServices") }}</AppButton>
          <AppButton data-maintenance="to-packages" @click="emit('open', 'packages')">{{ t("maintenance.toPackages") }}</AppButton>
        </div>
      </template>
    </div>
    <PowerDialog v-if="asking && power" :server-id="server.id" :server-name="server.name" :kind="asking" :power="power" :forecast="view.forecast" @submit="submit" @close="asking = null" @recheck="store.readForecast(server.id)" />
  </ListFrame>
</template>

<style scoped>
@layer components {
  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    overflow: auto;

    > * {
      flex: none;
    }
  }

  .need {
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--info-soft);
    overflow-wrap: anywhere;

    &.warn {
      background: var(--warn-soft);
      color: var(--warn);
    }
  }

  .elsewhere {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    color: var(--muted);

    & p {
      flex: 1 1 260px;
    }
  }
}
</style>
