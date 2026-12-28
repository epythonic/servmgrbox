<!--
  Боковое меню сервера: имя и действия сверху, дерево разделов под ними.
  В узком виде остаются значки, а группа раскрывается всплывающим меню.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { useHelp } from "@/features/help/store";
import { useSettings } from "@/features/settings/store";
import ProblemMark from "@/features/problems/ProblemMark.vue";
import { worstOf } from "@/features/problems/rules";
import { useProblems } from "@/features/problems/store";
import { useServers } from "@/features/servers/store";
import type { ProblemLevel, ServerProfile } from "@/shared/api/models";
import { capabilitiesOf, isConnected } from "@/shared/api/sessions";
import { groupOf, missingRequirement, navigation, sections, type SectionId } from "@/shared/sections";
import AppIcon from "@/shared/ui/AppIcon.vue";
import type { MenuItem } from "@/shared/ui/MenuList.vue";
import PopupMenu from "@/shared/ui/PopupMenu.vue";
import StatusDot from "@/shared/ui/StatusDot.vue";
import { useDock } from "./dock";
import { missingText } from "./missing";
import SectionTree from "./SectionTree.vue";
import { useWorkspace } from "./workspace";

const { server, section } = defineProps<{ server: ServerProfile; section: SectionId }>();
const { t } = useI18n();
const settings = useSettings();
const workspace = useWorkspace();
const servers = useServers();
const dock = useDock();
const problems = useProblems();
const help = useHelp();
/** Открыта ли сейчас статья об этом разделе. */
const helpShown = computed(() => help.open && help.place.article === section);
/** Разделы, куда ведут проблемы сервера, и самый тяжёлый уровень каждого. */
const marks = computed<ReadonlyMap<SectionId, ProblemLevel>>(() => problems.sectionsOf(server.id));
/** Сколько терминалов и журналов этого сервера открыто в нижней панели. */
const opened = computed(() => ({ terminal: dock.countOf(server.id, "terminal"), logs: dock.countOf(server.id, "logs") }));

/** В узком окне полное меню не оставило бы места содержимому. */
const narrowWindow = window.matchMedia("(max-width: 899px)");
const windowIsNarrow = ref(narrowWindow.matches);
/** Запоминает новую ширину окна. */
const onWidthChange = (event: MediaQueryListEvent): void => { windowIsNarrow.value = event.matches; };
narrowWindow.addEventListener("change", onWidthChange);
onBeforeUnmount(() => { narrowWindow.removeEventListener("change", onWidthChange); });

const narrow = computed(() => settings.sidebarCollapsed || windowIsNarrow.value);
const connected = computed(() => isConnected(server.id));
const capabilities = computed(() => capabilitiesOf(server.id));

// Раздел могли открыть из палитры или изнутри экрана: его строка должна быть видна.
watch(() => section, (id) => {
  const group = groupOf(id);
  if (group) settings.toggleGroup(group, true);
});

/** Действие с сервером. */
type ServerAction = "connect" | "disconnect" | "edit" | "switchToKey" | "close";

const actions = computed<MenuItem<ServerAction>[]>(() => [
  connected.value ? { id: "disconnect", label: t("sidebar.disconnect"), icon: "stop" } : { id: "connect", label: t("sidebar.connect"), icon: "play" },
  { id: "edit", label: t("sidebar.edit"), icon: "edit" },
  ...(server.authMethod === "password" ? [{ id: "switchToKey" as const, label: t("sidebar.switchToKey"), icon: "key" as const }] : []),
  { id: "close", label: t("sidebar.close"), icon: "close" },
]);

/** Выполняет действие из меню сервера. */
function run(action: ServerAction): void {
  if (action === "connect") workspace.connect(server.id);
  else if (action === "disconnect") void workspace.disconnect(server.id);
  else if (action === "switchToKey") void workspace.switchToKey(server.id);
  else if (action === "close") void workspace.closeTab(server.id);
  else servers.openForm("edit", server.id);
}

/** Разделы группы для всплывающего меню узкого вида. */
function groupItems(children: readonly SectionId[]): MenuItem<SectionId>[] {
  return children.map((id) => {
    const missing = missingRequirement(id, capabilities.value);
    const mark = marks.value.get(id);
    return { id, label: mark ? `${t(`sections.${id}`)}: ${t(`problems.level.${mark}`)}` : t(`sections.${id}`), icon: sections[id].icon, selected: id === section, unavailable: missing ? missingText(missing, capabilities.value) : undefined };
  });
}

/** Уровень самой тяжёлой проблемы среди разделов группы. */
function groupMark(children: readonly SectionId[]): ProblemLevel | null {
  return worstOf(children.flatMap((id) => marks.value.get(id) ?? []));
}

/** Подпись раздела верхнего уровня в узком виде вместе с причиной недоступности. */
function title(id: SectionId): string {
  const missing = missingRequirement(id, capabilities.value);
  return missing ? `${t(`sections.${id}`)}. ${missingText(missing, capabilities.value)}` : t(`sections.${id}`);
}
</script>

<template>
  <nav :class="['side-bar', { narrow }]" :aria-label="t('sidebar.label')">
    <div class="head">
      <PopupMenu :items="actions" :label="t('sidebar.actions', { name: server.name })" button-class="server-button" @select="run">
        <template #button>
          <StatusDot :connected="connected" />
          <span v-if="!narrow" class="server">
            <strong>{{ server.name }}</strong>
            <span class="address">{{ server.username }}@{{ server.host }}</span>
          </span>
          <AppIcon v-if="!narrow" name="more" :size="16" />
        </template>
      </PopupMenu>
    </div>

    <div class="sections">
      <SectionTree v-if="!narrow" :current="section" :expanded="settings.expandedGroups" :capabilities="capabilities" :opened="opened" :marks="marks" @select="workspace.openSection" @toggle="settings.toggleGroup($event)" />
      <template v-for="item in navigation" v-else :key="item.id">
        <button v-if="item.kind === 'section'" type="button" :class="['icon-row', { selected: item.id === section }]" :data-section="item.id" :aria-label="title(item.id)" :title="title(item.id)" :aria-current="item.id === section ? 'page' : undefined" @click="workspace.openSection(item.id)">
          <AppIcon :name="sections[item.id].icon" />
        </button>
        <PopupMenu v-else :items="groupItems(item.children)" :label="t(`groups.${item.id}`)" :button-class="groupOf(section) === item.id ? 'icon-row selected' : 'icon-row'" @select="workspace.openSection">
          <template #button>
            <AppIcon :name="item.icon" />
            <ProblemMark v-if="groupMark(item.children)" class="corner" :level="groupMark(item.children) ?? 'attention'" :size="13" />
          </template>
        </PopupMenu>
      </template>
    </div>

    <div class="foot">
      <button type="button" :class="['icon-row', 'wide', { selected: helpShown }]" data-shell="help" :aria-label="t('help.open', { section: t(`sections.${section}`) })" :title="t('help.open', { section: t(`sections.${section}`) })" :aria-expanded="helpShown" @click="help.toggle(section)">
        <AppIcon name="help" />
        <span v-if="!narrow">{{ t("help.title") }}</span>
      </button>
      <button v-if="!windowIsNarrow" type="button" class="icon-row wide" data-shell="collapse" :aria-label="narrow ? t('sidebar.expand') : t('sidebar.collapse')" :title="narrow ? t('sidebar.expand') : t('sidebar.collapse')" @click="settings.sidebarCollapsed = !settings.sidebarCollapsed">
        <AppIcon :name="narrow ? 'expand' : 'collapse'" />
        <span v-if="!narrow">{{ t("sidebar.collapse") }}</span>
      </button>
    </div>
  </nav>
</template>

<style scoped>
@layer components {
  .side-bar {
    display: flex;
    flex: 0 0 260px;
    flex-direction: column;
    min-height: 0;
    border-right: 1px solid var(--line);
    background: var(--panel);

    &.narrow {
      flex-basis: 54px;
    }
  }

  .head,
  .foot {
    flex: none;
    padding: 8px;
    border-bottom: 1px solid var(--line);
  }

  .foot {
    border-top: 1px solid var(--line);
    border-bottom: 0;
  }

  .head :deep(.server-button) {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    height: 44px;
    padding: 0 10px;
    border-radius: 6px;

    &:hover {
      background: var(--hover);
    }
  }

  .narrow .head :deep(.server-button) {
    justify-content: center;
    padding: 0;
  }

  .server {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;

    > * {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }

    strong {
      font-weight: 600;
    }
  }

  .address {
    color: var(--muted);
    font: 13px var(--mono);
  }

  .sections {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
    padding: 8px;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
    scrollbar-width: thin;

    /* В низком окне значки прокручиваются, а не сжимаются. */
    > * {
      flex: none;
    }
  }

  .side-bar :deep(.icon-row) {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    width: 100%;
    height: 34px;
    border-radius: 6px;
    color: var(--muted);

    &:hover {
      background: var(--hover);
    }

    &.selected {
      background: var(--sel);
      color: var(--acc);
    }
  }

  .corner {
    position: absolute;
    top: 2px;
    right: 2px;
  }

  .side-bar:not(.narrow) .icon-row.wide {
    justify-content: flex-start;
    padding: 0 8px;
  }
}
</style>
