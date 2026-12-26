<!--
  Корень интерфейса. Запускает приложение по порядку: можно ли открыть данные,
  настройки вида, старый код с его окнами, вкладки прошлого запуска. Дальше раскладывает
  каркас и держит клавиши, общие для всего окна.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import ConnectCard from "@/features/servers/ConnectCard.vue";
import ServerList from "@/features/servers/ServerList.vue";
import SettingsDialog from "@/features/settings/SettingsDialog.vue";
import { useSettings } from "@/features/settings/store";
import { legacy, mountLegacy, useLegacy } from "@/legacy/bridge";
import { getStartupError } from "@/shared/api/backend";
import type { StartupError } from "@/shared/api/models";
import { operations, watchTransfers } from "@/shared/api/operations";
import { useCommands } from "@/features/commands/store";
import { useLogs } from "@/features/logs/store";
import { useTerminals } from "@/features/terminal/store";
import { useTunnels } from "@/features/tunnels/store";
import { onCloseRequested, platform, setQuitLabel } from "@/shared/api/window";
import { errorText } from "@/shared/lib/error-text";
import { hasUnsavedWork, navigationHeld } from "@/shared/lib/navigation-lock";
import { saveFailure } from "@/shared/lib/save-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction, dismissConfirm } from "@/shared/ui/confirm";
import ConfirmDialog from "@/shared/ui/ConfirmDialog.vue";
import AppHeader from "./AppHeader.vue";
import CommandPalette from "./CommandPalette.vue";
import { useDock } from "./dock";
import DockPanel from "./DockPanel.vue";
import OperationBar from "./OperationBar.vue";
import { useOperationTexts } from "./operations";
import { screens } from "./screens";
import { shortcutFor } from "./shortcuts";
import SideBar from "./SideBar.vue";
import StartupErrorScreen from "./StartupErrorScreen.vue";
import { useWorkspace } from "./workspace";

const { t, locale } = useI18n();
const settings = useSettings();
const workspace = useWorkspace();
const dock = useDock();
const { titleOf } = useOperationTexts();
const stage = useTemplateRef("stage");

const startupError = shallowRef<StartupError | null>(null);
/** Сбой запуска, который бэкенд не предусмотрел. */
const crash = ref("");
/** Окно каркаса поверх экрана. Одновременно открыто не больше одного. */
const overlay = ref<"palette" | "settings" | null>(null);

const ready = computed(() => workspace.restored && legacy.value.ready);
/** Экран раздела выбранной вкладки; `null` — ни одна вкладка не выбрана. */
const screen = computed(() => (workspace.active ? screens[workspace.active.section] : null));
const blocked = computed(() => legacy.value.dialogOpen);
/** Навигация запрещена: открыт вопрос старого кода или окно экрана с несохранённым или незавершённым. */
const locked = computed(() => blocked.value || navigationHeld.value);

// Вопрос старого кода мог появиться позже окна каркаса: ответ сервера пришёл,
// когда палитра уже открыта. Окно каркаса лежит в верхнем слое и заслонило бы
// вопрос, а Escape, которым его закрывают, ответил бы на вопрос отказом.
watch(blocked, (value) => {
  if (!value) return;
  overlay.value = null;
  dismissConfirm();
});

/**
 * Можно ли закрыть окно. Несохранённый текст в окне экрана закрытие потеряет,
 * поэтому о нём спрашивают первым. Действие, идущее на сервере, и программу в
 * терминале закрытие прервёт, и чем они кончились, уже никто не узнает, поэтому
 * сначала вопрос, один на всё. Чтения и то, что только ждёт очереди, закрытию не
 * мешают.
 */
async function mayClose(): Promise<boolean> {
  if (hasUnsavedWork()) {
    const agreed = await confirmAction({
      title: t("app.confirmUnsaved.title"),
      text: [t("app.confirmUnsaved.text")],
      confirmLabel: t("app.confirmUnsaved.quit"),
      cancelLabel: t("app.confirmUnsaved.stay"),
    });
    if (!agreed) return false;
  }
  // Ответ терминалов идёт до двух секунд: действия смотрят после него, чтобы не пропустить новое.
  const programs = await dock.losses(() => true);
  const running = operations.value.active.filter((operation) => operation.state === "running" && operation.kind !== "read");
  if (!running.length && !programs.length) return true;
  return confirmAction({
    title: t("operations.confirmQuit.title"),
    text: [...(running.length ? [t("operations.confirmQuit.text", { names: running.map(titleOf).join(", ") })] : []), ...programs],
    confirmLabel: t("operations.confirmQuit.quit"),
    cancelLabel: t("operations.confirmQuit.stay"),
  });
}

// Меню приложения рисует система, а не интерфейс: свой пункт в нём подписывается на языке интерфейса.
watch(locale, () => { void setQuitLabel(t("app.quit")).catch(() => undefined); }, { immediate: true });

/** Готовит приложение к работе. */
async function start(): Promise<void> {
  try {
    startupError.value = await getStartupError();
    if (startupError.value || !stage.value) return;
    await settings.load();
    await watchTransfers();
    await useTunnels().watch();
    await useCommands().watch();
    await useTerminals().watch();
    await useLogs().watch();
    await onCloseRequested(mayClose);
    await mountLegacy(stage.value);
    await workspace.restore();
  } catch (error) {
    crash.value = errorText(error);
  }
}

/**
 * Повторяет запуск с чистого листа. Окно загружается заново, а не продолжает с
 * места сбоя: часть подписок на события уже действует, и вторая такая же
 * показывала бы вывод терминалов дважды.
 */
function startAgain(): void {
  window.location.reload();
}

/** Открывает окно каркаса, если его не заслонит вопрос старого кода. */
function open(name: "palette" | "settings"): void {
  if (ready.value && !locked.value) overlay.value = name;
}

/** Закрывает настройки и открывает окно паролей: оно пока в старом коде. */
function openVault(): void {
  overlay.value = null;
  useLegacy().openVault();
}

/** Клавиши каркаса. Перехватываются раньше, чем их увидит терминал. */
function onKeydown(event: KeyboardEvent): void {
  const inTerminal = event.target instanceof Element && event.target.closest(".xterm") !== null;
  const shortcut = shortcutFor(event, platform, inTerminal);
  if (!shortcut) return;
  event.preventDefault();
  event.stopPropagation();
  if (shortcut === "palette") open("palette");
  // Окно выбора журнала лежит в панели: свёрнутое вместе с ней, оно держало бы всё приложение.
  else if (shortcut === "dock") { if (!locked.value) dock.toggle(); }
  else if (shortcut === "scaleReset") settings.resetScale();
  else settings.stepScale(shortcut === "scaleUp" ? 1 : -1);
}

/** Меню WebView («Обновить», «Назад») в приложении не нужно и сбивает с толку. */
function preventContextMenu(event: Event): void {
  event.preventDefault();
}

onMounted(() => {
  window.addEventListener("keydown", onKeydown, { capture: true });
  window.addEventListener("contextmenu", preventContextMenu, { capture: true });
  void start();
});
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown, { capture: true });
  window.removeEventListener("contextmenu", preventContextMenu, { capture: true });
});
</script>

<template>
  <div class="app">
    <AppHeader :ready="ready" :blocked="locked" @palette="open('palette')" @settings="open('settings')" />
    <div v-if="saveFailure" class="notice" role="alert">
      <span>{{ t("app.saveFailed", { reason: saveFailure }) }}</span>
      <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" @click="saveFailure = null" />
    </div>
    <div class="workspace">
      <SideBar v-if="ready && workspace.active && workspace.activeServer" :key="workspace.active.serverId" :server="workspace.activeServer" :section="workspace.active.section" :inert="locked" />
      <main class="main">
        <div v-show="!dock.visible || dock.mode !== 'maximized'" class="screen" :inert="blocked">
          <StartupErrorScreen v-if="startupError" :error="startupError" />
          <div v-else-if="crash" class="boot" role="alert">
            <strong>{{ t("app.startFailed") }}</strong>
            <span>{{ crash }}</span>
            <AppButton @click="startAgain">{{ t("app.retry") }}</AppButton>
          </div>
          <template v-else-if="ready">
            <!-- Ошибка действия, начатого до перехода сюда: своего экрана у неё уже нет. -->
            <p v-if="legacy.error" class="error" role="alert">
              <span>{{ legacy.error }}</span>
              <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" @click="useLegacy().dismissError()" />
            </p>
            <!-- Экран создаётся заново для каждого сервера: его чтения и расписание принадлежат одному серверу. -->
            <component :is="screen" v-if="workspace.shown === 'screen' && screen && workspace.activeServer" :key="workspace.activeServer.id" :server="workspace.activeServer" @open="workspace.openSection" />
            <p v-else-if="workspace.shown === 'connecting' && workspace.activeServer" class="boot" role="status" data-shell="connecting">{{ t("connect.connecting", { name: workspace.activeServer.name }) }}</p>
            <ConnectCard v-else-if="workspace.active && workspace.activeServer" :server="workspace.activeServer" :section="workspace.active.section" @connect="workspace.connect(workspace.active.serverId)" />
            <ServerList v-else :open-ids="workspace.tabs.map((tab) => tab.serverId)" @open="workspace.connect" />
          </template>
          <div v-else-if="legacy.error" class="boot" role="alert">
            <strong>{{ t("app.legacyFailed") }}</strong>
            <span>{{ legacy.error }}</span>
            <AppButton @click="useLegacy().reload()">{{ t("app.retry") }}</AppButton>
          </div>
          <p v-else class="boot" role="status">{{ t("app.loading") }}</p>
        </div>
        <DockPanel v-if="ready" :inert="blocked" />
        <!-- Узел старого кода. Он на месте всегда: в нём живут окна с вопросами. -->
        <div ref="stage" class="stage" />
      </main>
    </div>
    <!-- Не блокируется окнами: отменить операцию нужно и тогда, когда открыт редактор. -->
    <OperationBar v-if="ready" />
    <CommandPalette v-if="overlay === 'palette'" @close="overlay = null" @settings="open('settings')" />
    <SettingsDialog v-if="overlay === 'settings'" @close="overlay = null" @vault="openVault" />
    <ConfirmDialog />
  </div>
</template>

<style scoped>
@layer components {
  .app {
    display: flex;
    flex-direction: column;
    height: 100vh;
  }

  .workspace {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  .screen {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    scrollbar-color: var(--line-strong) transparent;
  }

  .stage {
    display: contents;
  }

  .boot {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 80px 24px;
    color: var(--muted);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 14px 14px 0;
    padding: 8px 8px 8px 14px;
    border: 1px solid var(--err);
    border-radius: 8px;
    background: var(--err-soft);
    color: var(--err);
    overflow-wrap: anywhere;
  }

  .notice {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 6px 8px 6px 14px;
    background: var(--warn-soft);
    color: var(--text);
  }
}
</style>
