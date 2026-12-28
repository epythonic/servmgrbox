<!--
  Верхняя полоса: вкладки серверов, поиск, настройки и кнопки окна. За свободное
  место окно перетаскивают. На macOS кнопки окна рисует система поверх полосы, и
  полоса только оставляет под них место.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { useI18n } from "vue-i18n";
import ProblemMenu from "@/features/problems/ProblemMenu.vue";
import { useServers } from "@/features/servers/store";
import { useSettings } from "@/features/settings/store";
import { platform, watchFullscreen } from "@/shared/api/window";
import { isConnected } from "@/shared/api/sessions";
import AppButton from "@/shared/ui/AppButton.vue";
import AppIcon from "@/shared/ui/AppIcon.vue";
import ServerTabs from "./ServerTabs.vue";
import WindowControls from "./WindowControls.vue";
import { useWorkspace } from "./workspace";

/** `ready` — список серверов загружен; `blocked` — открыт вопрос, навигация недоступна. */
defineProps<{ ready: boolean; blocked: boolean }>();
const emit = defineEmits<{ palette: []; settings: []; check: [] }>();
const { t } = useI18n();
const workspace = useWorkspace();
const settings = useSettings();
const servers = useServers();
/** Подключённые серверы в порядке вкладок: за ними следит список проблем. */
const watched = computed(() => workspace.tabs.flatMap(({ serverId }) => (isConnected(serverId) ? [{ id: serverId, name: servers.find(serverId)?.name ?? "" }] : [])));
const shortcut = platform === "macos" ? "⌘ K" : "Ctrl K";

/** Сколько точек экрана слева занимают системные кнопки вместе с полями. */
const systemButtonsWidth = 80;
/** Окно на весь экран: системных кнопок в нём нет. */
const fullscreen = ref(false);
/** Ширина места под системные кнопки. Масштаб интерфейса их не меняет, поэтому отступ на него делится. */
const systemButtons = computed(() => (platform === "macos" && !fullscreen.value ? `${systemButtonsWidth / (settings.scale / 100)}px` : null));

if (platform === "macos") {
  let stop: (() => void) | null = null;
  let gone = false;
  onMounted(async () => {
    // Не ответило окно — место под кнопки остаётся: пустота лучше кнопок поверх вкладок.
    const unwatch = await watchFullscreen((value) => { fullscreen.value = value; }).catch(() => null);
    if (gone) unwatch?.();
    else stop = unwatch;
  });
  onBeforeUnmount(() => {
    gone = true;
    stop?.();
  });
}
</script>

<template>
  <header class="app-header" data-tauri-drag-region>
    <div v-if="systemButtons" class="system-buttons" data-shell="system-buttons" data-tauri-drag-region :style="{ inlineSize: systemButtons }" />
    <div class="brand" data-tauri-drag-region>
      <img src="@/app-icon.svg" alt="" width="20" height="20" draggable="false" />
      <span class="wordmark" data-tauri-drag-region>servmgrbox</span>
    </div>
    <div v-if="ready" class="navigation" :inert="blocked">
      <ServerTabs />
      <button type="button" :class="['add', { active: workspace.activeId === null }]" data-shell="server-list" :aria-label="t('tabs.add')" :title="t('tabs.add')" :aria-pressed="workspace.activeId === null" @click="workspace.activate(null)">
        <AppIcon name="plus" :size="16" />
      </button>
    </div>
    <div class="spacer" data-tauri-drag-region />
    <div v-if="ready" class="tools" :inert="blocked">
      <button type="button" class="search" data-shell="palette" :aria-label="t('header.search')" :title="t('header.search')" @click="emit('palette')">
        <AppIcon name="search" :size="15" />
        <span class="text">{{ t("header.search") }}</span>
        <kbd>{{ shortcut }}</kbd>
      </button>
      <ProblemMenu :servers="watched" :name-of="(id) => servers.find(id)?.name ?? ''" @open="workspace.openOn" @check="emit('check')" />
      <AppButton variant="quiet" icon="settings" data-shell="settings" :label="t('header.settings')" @click="emit('settings')" />
    </div>
    <WindowControls v-if="platform !== 'macos'" />
  </header>
</template>

<style scoped>
@layer components {
  .app-header {
    display: flex;
    align-items: stretch;
    height: var(--titlebar-height);
    border-bottom: 1px solid var(--line);
    background: var(--panel);
    user-select: none;
  }

  .system-buttons {
    flex: none;
  }

  .brand {
    display: flex;
    flex: none;
    align-items: center;
    gap: 8px;
    padding: 0 14px;
    border-right: 1px solid var(--line);
    font-weight: 600;

    img {
      pointer-events: none;
    }
  }

  .navigation {
    display: flex;
    min-width: 0;
  }

  .add {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    color: var(--muted);

    &:hover {
      background: var(--hover);
    }

    &.active {
      background: var(--bg);
      box-shadow: inset 0 2px 0 var(--acc);
      color: var(--text);
    }
  }

  .spacer {
    flex: 1 0 24px;
  }

  .tools {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 28px;
    padding: 0 10px;
    border: 1px solid var(--line);
    border-radius: 6px;
    color: var(--muted);

    &:hover {
      background: var(--hover);
    }
  }

  kbd {
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--raise);
    color: var(--text);
    font: 13px var(--mono);
  }

  @media (max-width: 960px) {
    .wordmark,
    .search .text {
      display: none;
    }
  }
}
</style>
