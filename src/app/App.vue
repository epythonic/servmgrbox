<!--
  Корень интерфейса. Запускает приложение по порядку: можно ли открыть данные,
  настройки вида, список серверов, вкладки прошлого запуска. Дальше раскладывает
  каркас и держит клавиши, общие для всего окна.
-->
<script setup lang="ts">
import { computed, onBeforeUnmount, nextTick, onMounted, ref, shallowRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import HelpPanel from "@/features/help/HelpPanel.vue";
import { useHelp } from "@/features/help/store";
import InventoryDialog from "@/features/inventory/InventoryDialog.vue";
import InventoryHits from "@/features/inventory/InventoryHits.vue";
import { useInventory } from "@/features/inventory/store";
import { useSweep } from "@/features/inventory/sweep-store";
import SweepPanel from "@/features/inventory/SweepPanel.vue";
import NewsStack from "@/features/problems/NewsStack.vue";
import ServerSummary from "@/features/problems/ServerSummary.vue";
import { useProblems } from "@/features/problems/store";
import { useSummaries } from "@/features/problems/summaries";
import ConnectCard from "@/features/servers/ConnectCard.vue";
import ServerCaution from "@/features/servers/ServerCaution.vue";
import ServerDialog from "@/features/servers/ServerDialog.vue";
import ServerList from "@/features/servers/ServerList.vue";
import { useServers } from "@/features/servers/store";
import SettingsDialog from "@/features/settings/SettingsDialog.vue";
import { useSettings } from "@/features/settings/store";
import VaultDialog from "@/features/vault/VaultDialog.vue";
import { getStartupError } from "@/shared/api/backend";
import type { ServerSaveResult, StartupError } from "@/shared/api/models";
import { operations, setPrompts, watchTransfers } from "@/shared/api/operations";
import { useCommands } from "@/features/commands/store";
import { useLogs } from "@/features/logs/store";
import { useTerminals } from "@/features/terminal/store";
import { useTunnels } from "@/features/tunnels/store";
import { noteUse } from "@/shared/api/vault";
import { onCloseRequested, platform, setQuitLabel } from "@/shared/api/window";
import { useAgentLogins } from "@/shared/lib/agent-logins";
import { errorText } from "@/shared/lib/error-text";
import { hasUnsavedWork, navigationHeld } from "@/shared/lib/navigation-lock";
import { saveFailure } from "@/shared/lib/save-failure";
import { describeServerError } from "@/shared/lib/server-failure";
import AppButton from "@/shared/ui/AppButton.vue";
import { confirmAction } from "@/shared/ui/confirm";
import ConfirmDialog from "@/shared/ui/ConfirmDialog.vue";
import AppHeader from "./AppHeader.vue";
import CommandPalette from "./CommandPalette.vue";
import { useDock } from "./dock";
import DockPanel from "./DockPanel.vue";
import { useInventoryWatch } from "./inventory-watch";
import { mayChange } from "./leaving";
import OperationBar from "./OperationBar.vue";
import { useOperationTexts } from "./operations";
import { useProblemWatch } from "./problem-watch";
import QuestionDialogs from "./QuestionDialogs.vue";
import { prompts, questionOpen } from "@/shared/lib/questions";
import { removeServer } from "./remove-server";
import { screens } from "./screens";
import { shortcutFor } from "./shortcuts";
import SideBar from "./SideBar.vue";
import StartupErrorScreen from "./StartupErrorScreen.vue";
import { useSummaryWatch } from "./summary-watch";
import { useWorkspace } from "./workspace";
import { watchUse } from "./use-watch";

const { t, locale } = useI18n();
const settings = useSettings();
const workspace = useWorkspace();
const dock = useDock();
const agentLogins = useAgentLogins();
const servers = useServers();
const help = useHelp();
const { titleOf, serverName } = useOperationTexts();
const { checkAll } = useProblemWatch();
useSummaryWatch();
useInventoryWatch();
const inventory = useInventory();
const sweep = useSweep();

const startupError = shallowRef<StartupError | null>(null);
/** Сбой запуска, который бэкенд не предусмотрел. */
const crash = ref("");
/** Окно каркаса поверх экрана. Одновременно открыто не больше одного. */
const overlay = ref<"palette" | "settings" | "vault" | null>(null);

/** Сервер, опись которого открыта. */
const described = ref<string | null>(null);
const describedServer = computed(() => servers.find(described.value));
/** У скольких серверов опись не полна: тогда «не нашлось» говорит не обо всех. */
const unknown = computed(() => inventory.unknownAmong(servers.list));

const ready = computed(() => workspace.restored && servers.ready);
/** Экран раздела выбранной вкладки; `null` — ни одна вкладка не выбрана. */
const screen = computed(() => (workspace.active ? screens[workspace.active.section] : null));
/** О чём справка сейчас: об открытом разделе, а без него — о начале работы. */
const helpTopic = computed(() => workspace.active?.section ?? "start");
/** Навигация запрещена: открыт вопрос операции или окно с несохранённым или незавершённым. */
const locked = computed(() => questionOpen.value || navigationHeld.value);
/** Почему не прочитан список серверов. */
const listFailure = computed(() => (servers.failure === null ? null : describeServerError(servers.failure)));

// Вопрос операции мог прийти, когда палитра или настройки уже открыты: терять в
// них нечего, а вопрос должен быть виден один. Окно паролей с набранным остаётся под ним.
watch(questionOpen, (asked) => {
  if (asked && overlay.value !== "vault") overlay.value = null;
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

/** Отписка от событий, по которым видно, что приложением пользуются. */
let unwatchUse: (() => void) | undefined;
onBeforeUnmount(() => unwatchUse?.());

/** Готовит приложение к работе. */
async function start(): Promise<void> {
  try {
    startupError.value = await getStartupError();
    if (startupError.value) return;
    setPrompts(prompts);
    await settings.load();
    await watchTransfers();
    await useTunnels().watch();
    await useCommands().watch();
    await useTerminals().watch();
    await useLogs().watch();
    await onCloseRequested(mayClose);
    unwatchUse ??= watchUse(noteUse);
    await servers.load();
    await useProblems().load();
    await Promise.all([useSummaries().load(), inventory.load()]);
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

/** Открывает окно каркаса, если навигация сейчас разрешена. */
function open(name: "palette" | "settings"): void {
  if (ready.value && !locked.value) overlay.value = name;
}

/** Меняет палитру на справку. Палитра сначала возвращает фокус туда, где он был: туда же его вернёт справка. */
function helpFromPalette(): void {
  overlay.value = null;
  void nextTick(() => { help.ask(helpTopic.value); });
}

/** Вносит сохранённый сервер и закрывает форму. */
function onServerSaved(result: ServerSaveResult, created: boolean, connect: boolean): void {
  // Форма держит навигацию: вкладка откроется, только когда её уже нет.
  servers.closeForm();
  void nextTick(() => { workspace.serverSaved(result, created, connect); });
}

/** Клавиши каркаса. Перехватываются раньше, чем их увидит терминал. */
function onKeydown(event: KeyboardEvent): void {
  const inTerminal = event.target instanceof Element && event.target.closest(".xterm") !== null;
  const shortcut = shortcutFor(event, platform, inTerminal);
  if (!shortcut) return;
  event.preventDefault();
  event.stopPropagation();
  if (shortcut === "palette") open("palette");
  else if (shortcut === "help") { if (ready.value && !locked.value) help.toggle(helpTopic.value); }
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
    <AppHeader :ready="ready" :blocked="locked" @palette="open('palette')" @settings="open('settings')" @check="checkAll" />
    <div v-if="saveFailure" class="notice" role="alert">
      <span>{{ t("app.saveFailed", { reason: saveFailure }) }}</span>
      <AppButton variant="quiet" icon="close" :label="t('app.dismiss')" @click="saveFailure = null" />
    </div>
    <div class="workspace">
      <SideBar v-if="ready && workspace.active && workspace.activeServer" :key="workspace.active.serverId" :server="workspace.activeServer" :section="workspace.active.section" :inert="locked" />
      <main class="main">
        <!-- Вне раздела: развёрнутая панель его скрывает, а предостережение нужно и в терминале. -->
        <ServerCaution v-if="ready && workspace.active && workspace.activeServer?.card.caution" :key="`${workspace.activeServer.id}:${workspace.activeServer.card.caution}`" :name="workspace.activeServer.name" :text="workspace.activeServer.card.caution" />
        <!-- Панель считает своё место от этого блока: строка над ним не отнимает его у раздела. -->
        <div class="stage">
          <div v-show="!dock.visible || dock.mode !== 'maximized'" class="screen">
            <StartupErrorScreen v-if="startupError" :error="startupError" />
            <div v-else-if="crash" class="boot" role="alert">
              <strong>{{ t("app.startFailed") }}</strong>
              <span>{{ crash }}</span>
              <AppButton @click="startAgain">{{ t("app.retry") }}</AppButton>
            </div>
            <template v-else-if="ready">
              <!-- Экран создаётся заново для каждого сервера: его чтения и расписание принадлежат одному серверу. -->
              <component :is="screen" v-if="workspace.shown === 'screen' && screen && workspace.activeServer" :key="workspace.activeServer.id" :server="workspace.activeServer" @open="workspace.openSection" />
              <p v-else-if="workspace.shown === 'connecting' && workspace.activeServer" class="boot" role="status" data-shell="connecting">
                <span>{{ t("connect.connecting", { name: workspace.activeServer.name }) }}</span>
                <span v-if="agentLogins.isUsedBy(workspace.activeServer.id)">{{ t("connect.agent.hint") }}</span>
              </p>
              <ConnectCard v-else-if="workspace.active && workspace.activeServer" :server="workspace.activeServer" :section="workspace.active.section" @connect="workspace.connect(workspace.active.serverId)" @edit="(serverId, correction) => servers.openForm('edit', serverId, correction)" />
              <ServerList v-else :open-ids="workspace.tabs.map((tab) => tab.serverId)" :find="(server, query) => inventory.find(server, query) !== null" @open="workspace.connect" @remove="removeServer" @inventory="described = $event" @help="help.toggle('start')">
                <template #actions><AppButton icon="refresh" :disabled="sweep.busy" data-sweep="start" @click="sweep.start()">{{ t("inventory.sweep.start") }}</AppButton></template>
                <template #sweep><SweepPanel :name-of="serverName" @open="workspace.connect" /></template>
                <template #summary="{ server, query }">
                  <InventoryHits v-if="query.trim() && inventory.find(server, query)?.length" :hits="inventory.find(server, query) ?? []" />
                  <ServerSummary :server-id="server.id" />
                </template>
                <template v-if="unknown" #unknown>{{ t("inventory.unknown", { count: unknown }, unknown) }}</template>
              </ServerList>
            </template>
            <div v-else-if="listFailure" class="boot" role="alert" data-shell="list-failed">
              <strong>{{ t("servers.failure.list") }}</strong>
              <span>{{ listFailure.title }}</span>
              <AppButton @click="servers.load()">{{ t("app.retry") }}</AppButton>
            </div>
            <p v-else class="boot" role="status">{{ t("app.loading") }}</p>
          </div>
          <DockPanel v-if="ready" />
        </div>
      </main>
      <HelpPanel v-if="ready && help.open" :current="helpTopic" />
    </div>
    <!-- Не блокируется окнами: отменить операцию нужно и тогда, когда открыт редактор. -->
    <OperationBar v-if="ready" />
    <CommandPalette v-if="overlay === 'palette'" @close="overlay = null" @settings="open('settings')" @help="helpFromPalette" />
    <SettingsDialog v-if="overlay === 'settings'" @close="overlay = null" @vault="overlay = 'vault'" />
    <VaultDialog v-if="overlay === 'vault'" v-model:lock-minutes="settings.vaultLockMinutes" @close="overlay = null" />
    <ServerDialog v-if="servers.form" :request="servers.form" :leave="mayChange" @close="servers.closeForm()" @saved="onServerSaved" />
    <InventoryDialog v-if="describedServer && !servers.form" :server="describedServer" :name-of="serverName" @close="described = null" @edit="servers.openForm('edit', describedServer.id)" />
    <ConfirmDialog />
    <NewsStack :name-of="serverName" @open="workspace.openOn" />
    <QuestionDialogs />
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
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .main,
  .stage {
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
