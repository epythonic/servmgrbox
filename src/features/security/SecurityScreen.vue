<!--
  Экран «Обновления безопасности» одного сервера: какие исправления ждут, действуют
  ли установленные и ставятся ли они сами. Пакеты меняют «Пакеты», службы
  перезапускают «Службы»: сюда вынесены только ответы и настройка автоматических
  обновлений.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { useI18n } from "vue-i18n";
import type { PackageChange, ServerProfile } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import { usePolling } from "@/shared/lib/polling";
import { rebootText } from "@/shared/lib/reboot-need";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import ListFrame from "@/shared/ui/ListFrame.vue";
import AutoPanel from "./AutoPanel.vue";
import FixesPanel from "./FixesPanel.vue";
import OutdatedPanel from "./OutdatedPanel.vue";
import ReleasePanel from "./ReleasePanel.vue";
import { autoUpdatesPackage, refreshPeriodMs } from "./security";
import { useSecurity } from "./store";

const { server } = defineProps<{
  /** Сервер вкладки. Каркас создаёт экран заново для каждого сервера. */
  server: ServerProfile;
}>();
const emit = defineEmits<{
  /** Пользователь просит другой раздел и то, что открыть внутри него. */
  open: [section: SectionId, target?: SectionTarget];
}>();
const { t } = useI18n();
const store = useSecurity();

const view = computed(() => store.viewOf(server.id));
const state = computed(() => view.value.state);
const reboot = computed(() => (state.value ? rebootText(state.value.reboot) : null));

usePolling(() => store.read(server.id, true), refreshPeriodMs);
onMounted(() => { store.enter(server.id); });
onBeforeUnmount(() => { store.leave(server.id); });

/** Перечитывает всё сейчас, в том числе чужие процессы. */
function refresh(): void {
  void store.read(server.id, false);
  void store.readOutdated(server.id);
}

/** Просит «Пакеты» спросить об изменении. */
function change(asked: PackageChange): void {
  emit("open", "packages", { kind: "packageChange", change: asked });
}
</script>

<template>
  <ListFrame scope="security" :title="t('sections.security')" :ready="state !== null" :incomplete="null" :read-at="view.readAt" :period-ms="refreshPeriodMs" :failed="view.error !== null" :error="errorText(view.error)" :error-title="null" :failed-title="t('security.failed')" :notice="view.notice" :data-security-server="server.id" @refresh="refresh" @dismiss="store.setNotice(server.id, null)">
    <div v-if="state && reboot" class="body" data-security="body">
      <FixesPanel :state="state" @install="change({ kind: 'upgradeSecurity' })" @packages="emit('open', 'packages')" />
      <div v-if="state.reboot.state === 'needed'" class="note" role="status" data-security="reboot">
        <p>{{ t(`rebootNeed.${reboot.key}`, reboot.params) }}</p>
        <AppButton data-security="to-maintenance" @click="emit('open', 'maintenance')">{{ t("rebootNeed.open") }}</AppButton>
      </div>
      <OutdatedPanel :outdated="view.outdated" :read-at="view.outdatedAt" :reading="view.readingOutdated" :error="view.outdatedError" @again="store.readOutdated(server.id)" @service="emit('open', 'services', { kind: 'services', query: $event })" />
      <AutoPanel v-if="state.autoUpdates" :auto="state.autoUpdates" :acting="view.acting" @set="store.setAutoUpdates(server.id, $event)" @install="change({ kind: 'install', name: autoUpdatesPackage })" />
      <ReleasePanel :state="state" />
    </div>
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

  .note {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
    padding: 10px 12px;
    border-radius: 8px;
    background: var(--warn-soft);
    color: var(--warn);
    overflow-wrap: anywhere;

    & > p {
      flex: 1 1 240px;
      min-width: 0;
    }
  }
}
</style>
