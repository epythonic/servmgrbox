<!--
  Страница проекта: действия, что изменит применение файлов, службы, выбранная
  служба и файлы. Занимает место списка: действия относятся к тому, что названо
  в заголовке, и промахнуться строкой нельзя.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import type { SectionId, SectionTarget } from "@/shared/sections";
import AppButton from "@/shared/ui/AppButton.vue";
import { prepareTerminal, runningCopy, runProjectAction, runServiceAction, scaleService } from "./actions";
import ProjectActions from "./ProjectActions.vue";
import ProjectChanges from "./ProjectChanges.vue";
import ProjectFiles from "./ProjectFiles.vue";
import { projectActions, projectState, serviceRows, type ProjectRow } from "./projects";
import ScaleDialog from "./ScaleDialog.vue";
import ServicePanel from "./ServicePanel.vue";
import ServiceTable from "./ServiceTable.vue";
import StateMark from "./StateMark.vue";
import { useCompose } from "./store";

const { serverId, row } = defineProps<{ serverId: string; row: ProjectRow }>();
const emit = defineEmits<{ open: [section: SectionId, target?: SectionTarget] }>();
const { t } = useI18n();
const store = useCompose();

const state = computed(() => store.stateOf(serverId));
const profile = computed(() => state.value.profile);
const broken = computed(() => state.value.profileError !== null);
const program = computed(() => state.value.list?.program ?? null);
const byName = computed(() => state.value.list?.byName ?? false);
const acting = computed(() => store.isActing(serverId, row));
const services = computed(() => serviceRows(row.running, profile.value));
const chosen = computed(() => services.value.find((service) => service.name === state.value.service) ?? null);
const actions = computed(() => projectActions(row, {
  program: program.value, byName: byName.value, broken: broken.value, built: profile.value?.services.some((service) => service.built) ?? null,
}));
/** Служба, число копий которой меняют в окне: выбранной она к ответу может уже не быть. */
const scaling = ref<{ name: string; count: number } | null>(null);
let onPage = false;
onMounted(() => { onPage = true; });
onBeforeUnmount(() => { onPage = false; });

/** Отправляет выбранное в окне число копий. */
function scale(replicas: number): void {
  if (scaling.value) void scaleService(serverId, row, scaling.value.name, replicas);
  scaling.value = null;
}

/** Открывает журнал проекта или службы. Без программы Compose журнал службы читается у её контейнера. */
function openLogs(service?: string): void {
  const container = chosen.value?.containers[0]?.name;
  if (program.value === null) {
    if (container) emit("open", "logs", { kind: "logs", container });
  } else emit("open", "logs", { kind: "composeLogs", project: row.name, service });
}

/** Открывает терминал в работающем контейнере службы, если к этому времени со страницы не ушли. */
async function openTerminal(): Promise<void> {
  const copy = chosen.value && runningCopy(chosen.value);
  if (!copy) return;
  const target = await prepareTerminal(serverId, copy);
  if (target && onPage) emit("open", "terminal", target);
}
</script>

<template>
  <section class="project" :aria-label="row.name" :data-compose-project="row.name">
    <header>
      <AppButton icon="back" data-compose="back" @click="store.show(serverId, null)">{{ t("compose.actions.back") }}</AppButton>
      <h2>{{ row.name }}</h2>
      <StateMark :tone="projectState(row)" :text="t(`compose.state.${projectState(row)}`)" data-compose="project-state" />
      <span class="muted path">{{ row.directory ?? t("compose.unknownDirectory") }}</span>
    </header>
    <ProjectActions :name="row.name" :actions="actions" :started="row.running !== null" :acting="acting" :can-log="program !== null" @run="runProjectAction(serverId, row, $event)" @logs="openLogs()" @containers="emit('open', 'containers', { kind: 'containers', query: row.name })" />
    <ProjectChanges :profile="profile" :error="state.profileError" :started="row.running !== null" :by-name="byName" @retry="store.readProfile(serverId)" />
    <!-- Своя обёртка: таблица не сжимается, прокручивается вся страница. -->
    <div v-if="services.length"><ServiceTable :services="services" :selected="chosen?.name ?? null" @select="store.selectService(serverId, $event)" /></div>
    <ServicePanel v-if="chosen" :service="chosen" :acting="acting" :can-scale="row.running !== null && program !== null && !broken" @run="runServiceAction(serverId, row, chosen.name, $event)" @scale="scaling = { name: chosen.name, count: chosen.containers.length }" @logs="openLogs(chosen.name)" @terminal="openTerminal" @clear="store.selectService(serverId, null)" />
    <ProjectFiles :row="row" @folder="emit('open', 'files', { kind: 'folder', path: $event })" />
    <ScaleDialog v-if="scaling" :service="scaling.name" :count="scaling.count" @close="scaling = null" @submit="scale" />
  </section>
</template>

<style scoped>
@layer components {
  .project {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    overflow: auto;

    /* Содержимое держит свою высоту: иначе в низком окне блоки сжались бы вместо прокрутки. */
    & > * {
      flex: none;
    }
  }

  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 14px;
  }

  h2 {
    min-width: 0;
    font-size: 18px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }

  .path {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .muted {
    color: var(--muted);
  }
}
</style>
