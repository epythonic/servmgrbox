<!--
  Терминал одной вкладки нижней панели. Экран терминала создаётся вместе с
  вкладкой и живёт до её закрытия: скрытый, он продолжает разбирать вывод, поэтому
  ничего из напечатанного не теряется.
-->
<script setup lang="ts">
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme } from "@xterm/xterm";
import { computed, nextTick, onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from "vue";
import { useI18n } from "vue-i18n";
import { readClipboard, writeClipboard } from "@/shared/api/clipboard";
import type { ServerProfile } from "@/shared/api/models";
import { platform } from "@/shared/api/window";
import AppButton from "@/shared/ui/AppButton.vue";
import FailureReason from "@/shared/ui/FailureReason.vue";
import MenuList, { type MenuItem } from "@/shared/ui/MenuList.vue";
import { connectionFailureOf } from "@/shared/lib/connection-failure";
import { describeTerminalFailure } from "@/shared/lib/terminal-failure";
import { confirmAction } from "@/shared/ui/confirm";
import { pasteQuestion } from "./paste";
import { useTerminals } from "./store";

const { tabId, server, visible, wanted } = defineProps<{
  tabId: string;
  /** Сервер терминала; `null`, если его только что удалили. */
  server: ServerProfile | null;
  /** Видна ли вкладка сейчас. */
  visible: boolean;
  /** Пользователь выбрал этот терминал сам и собирается в нём набирать. */
  wanted: boolean;
}>();
const emit = defineEmits<{ /** Ввод идёт в терминал: просьба выполнена. */ focused: [] }>();
const { t } = useI18n();
const store = useTerminals();
const host = useTemplateRef("host");
const view = computed(() => store.viewOf(tabId));

/** Терминал тёмный в обеих темах: программы на сервере рассчитывают цвета на тёмный фон. */
const theme: ITheme = { background: "#0b1f1a", foreground: "#e8f1ec", cursor: "#ffc83d", selectionBackground: "#2b5b4a" };
const font = "14px 'IBM Plex Mono'";
/** Выход с дополнительного экрана, на котором рисуют `vim` и `less`. */
const leaveProgram = "\u001b[?1049l";
/** Мягкий сброс и отдельно мышь: её он не выключает, и щелчки уходили бы новой оболочке знаками. */
const softReset = "\u001b[!p\u001b[?1000l\u001b[?1006l\r\n";

// Когда мышь занята программой, выделяют с Option на macOS и с Shift в других системах; первое xterm само не включает.
const screen = new Terminal({ cursorBlink: true, fontFamily: "'IBM Plex Mono', 'SFMono-Regular', monospace", fontSize: 14, macOptionClickForcesSelection: true, scrollback: 10_000, theme });
const fitting = new FitAddon();
screen.loadAddon(fitting);

/** Подгоняет число знакомест под место. У скрытой вкладки места нет, и её размер остаётся прежним. */
function fit(): void {
  if (visible && host.value?.offsetParent) fitting.fit();
}

/**
 * Забирает ввод, если терминал выбрал пользователь. Одного появления на экране мало:
 * терминал появляется и при переходе на вкладку сервера, а набирают в это время
 * ещё не для него.
 */
function takeInput(): void {
  if (!visible || !wanted || !screen.element) return;
  screen.focus();
  emit("focused");
}

/** Место меняется вместе с окном, масштабом, деревом и границей панели. */
const observer = new ResizeObserver(fit);

/** Открывает оболочку или команду на нынешнем размере экрана. */
function launch(): void {
  fit();
  void store.start(tabId, screen.cols, screen.rows);
}

/**
 * Новая оболочка в той же вкладке: прежний текст остаётся выше. Выход с
 * дополнительного экрана возвращает и курсор, поэтому на обычном экране он не
 * нужен: курсор ушёл бы вверх, и новая оболочка писала бы поверх текста.
 */
function relaunch(): void {
  screen.write(`${screen.buffer.active.type === "alternate" ? leaveProgram : ""}${softReset}`);
  launch();
  screen.focus();
}

/** Что не удалось сделать с буфером обмена; `null` после следующей удачи. */
const clipboardFailure = ref<"copy" | "paste" | null>(null);

/** Кладёт выделенное в буфер. Без выделения прежнее содержимое буфера не трогает. */
async function copySelection(): Promise<void> {
  if (!screen.hasSelection()) return;
  clipboardFailure.value = await writeClipboard(screen.getSelection()).then(() => null, () => "copy" as const);
}

/** Вставляет текст; о нескольких строках сначала спрашивает, если программа выполнила бы их сразу. */
async function paste(text: string): Promise<void> {
  if (!text) return;
  clipboardFailure.value = null;
  const question = pasteQuestion(text, screen.modes.bracketedPasteMode);
  const agreed = !question || await confirmAction(question);
  // Пока спрашивали, могли перейти на другой сервер: строки выполнились бы там, где их уже не видно.
  if (!visible) return;
  if (agreed) screen.paste(text);
  screen.focus();
}

/** Забирает вставку раньше xterm: он отправил бы её программе не спрашивая. */
function onPaste(event: ClipboardEvent): void {
  event.preventDefault();
  event.stopPropagation();
  void paste(event.clipboardData?.getData("text") ?? "");
}

/** На macOS выделенное копирует окно, а не приложение: прежняя неудача после этого не важна. */
function onCopy(): void {
  if (screen.hasSelection()) clipboardFailure.value = null;
}

/** Вставка из меню: текст читает приложение, дальше путь тот же, что у клавиш. */
async function pasteFromClipboard(): Promise<void> {
  const text = await readClipboard().catch(() => null);
  if (text === null) clipboardFailure.value = "paste";
  else await paste(text);
}

/** Действие меню терминала. */
type MenuAction = "copy" | "paste" | "selectAll" | "clear";
/** Открытое меню: его место и пункты на миг щелчка. */
const menu = ref<{ left: number; top: number; items: MenuItem<MenuAction>[] } | null>(null);

/** Пункты меню. Выделение живёт внутри xterm, поэтому они собираются при каждом открытии. */
function menuItems(): MenuItem<MenuAction>[] {
  const modifier = platform === "macos" ? "⌘" : "Ctrl+Shift+";
  return [
    { id: "copy", label: t("terminal.menu.copy"), keys: `${modifier}C`, unavailable: screen.hasSelection() ? undefined : t("terminal.menu.nothingSelected") },
    { id: "paste", label: t("terminal.menu.paste"), keys: `${modifier}V`, unavailable: view.value?.state === "open" ? undefined : t("terminal.notOpened") },
    { id: "selectAll", label: t("terminal.menu.selectAll") },
    { id: "clear", label: t("terminal.clear") },
  ];
}

/**
 * Правая кнопка принадлежит меню. Без этого xterm снял бы или заменил
 * выделение, а программа с мышью получила бы щелчок. На macOS правый щелчок —
 * ещё и левый с Ctrl.
 */
function onMouseDown(event: MouseEvent): void {
  if (event.button !== 2 && !(platform === "macos" && event.button === 0 && event.ctrlKey)) return;
  event.preventDefault();
  event.stopPropagation();
}

/** Открывает меню у курсора. */
function onContextMenu(event: MouseEvent): void {
  event.preventDefault();
  event.stopPropagation();
  menu.value = { left: event.clientX, top: event.clientY, items: menuItems() };
}

/** Убирает меню; `refocus` — ввод снова идёт в терминал. */
function closeMenu(refocus: boolean): void {
  menu.value = null;
  if (refocus) screen.focus();
}

/** Выполняет выбранный пункт меню. */
function runMenu(action: MenuAction): void {
  if (action === "copy") void copySelection();
  else if (action === "paste") void pasteFromClipboard();
  else if (action === "selectAll") screen.selectAll();
  else screen.clear();
}

/**
 * Копирование и вставка на Linux и Windows: Ctrl+C и Ctrl+V принадлежат
 * программе. На macOS их делает само окно по Cmd+C и Cmd+V. `false` — xterm
 * клавишу не обрабатывает; вставку при этом выполняет окно.
 */
function onKey(event: KeyboardEvent): boolean {
  if (platform === "macos" || !event.ctrlKey || !event.shiftKey || event.altKey) return true;
  if (event.code === "KeyV") return false;
  if (event.code !== "KeyC") return true;
  event.preventDefault();
  if (event.type === "keydown") void copySelection();
  return false;
}

let detach: (() => void) | undefined;
let mounted = true;
onMounted(async () => {
  // Знакоместо измеряется при открытии: без шрифта оно вышло бы чужим.
  await document.fonts.load(font).catch(() => undefined);
  if (!mounted || !host.value) return;
  screen.open(host.value);
  screen.attachCustomKeyEventHandler(onKey);
  screen.onData((data) => { store.input(tabId, data); });
  screen.onResize(({ cols, rows }) => { store.resize(tabId, cols, rows); });
  detach = store.attach(tabId, (data, shown) => { screen.write(data, shown); });
  observer.observe(host.value);
  takeInput();
  launch();
});
onBeforeUnmount(() => {
  mounted = false;
  detach?.();
  observer.disconnect();
  screen.dispose();
});
watch(() => visible, async (shown) => {
  menu.value = null;
  if (!shown) {
    // Скрытый терминал не должен получать набранное, а снимет ли с него фокус сам
    // движок и когда, зависит от движка.
    screen.blur();
    return;
  }
  await nextTick();
  fit();
});
watch(() => visible && wanted, async () => {
  await nextTick();
  takeInput();
});

/** Что сказать о терминале, который не работает; пусто, пока сказать нечего. */
const status = computed(() => {
  const end = view.value?.end;
  if (!end) return "";
  if (end.kind === "lost") return end.detail ? `${t("terminal.end.lost")} ${end.detail}` : t("terminal.end.lost");
  if (end.kind === "closed") return t("terminal.end.closed");
  const subject = view.value.command === null ? "shell" : "command";
  if (end.status === null) return t(`terminal.end.${subject}Unknown`);
  return end.status === 0 ? t(`terminal.end.${subject}`) : t(`terminal.end.${subject}Code`, { code: end.status });
});
const refusal = computed(() => (view.value?.failure === null || view.value?.failure === undefined ? null : describeTerminalFailure(view.value.failure)));
/** Можно ли открыть заново прямо здесь: команду пользователя запускают там, где о ней спросят. */
const again = computed(() => (view.value?.state === "ended" || view.value?.state === "refused") && !view.value.once);
</script>

<template>
  <div class="terminal-pane" data-terminal="pane" :data-terminal-state="view?.state">
    <div class="head">
      <span v-if="server" class="where" :title="`${server.username}@${server.host}`"><strong>{{ server.name }}</strong> <span class="address">{{ server.username }}@{{ server.host }}</span></span>
      <span v-if="view?.state === 'opening' || view?.state === 'new'" class="muted" role="status">{{ t("terminal.opening") }}</span>
      <!-- Здесь, а не строкой ниже: от перемены размера xterm сбросил бы выделение, которое не удалось скопировать. -->
      <span v-if="clipboardFailure" class="failure" role="alert" :title="t(`terminal.clipboard.${clipboardFailure}`)" data-terminal="clipboard-failed">{{ t(`terminal.clipboard.${clipboardFailure}`) }}</span>
      <span class="space" />
      <AppButton variant="quiet" icon="trash" :label="t('terminal.clear')" data-terminal="clear" @click="screen.clear()" />
    </div>
    <p v-if="view?.inputLost" class="note" role="alert" data-terminal="input-lost">{{ t("terminal.failure.inputFull") }}</p>
    <div v-if="status || view?.state === 'refused'" class="note" role="status" data-terminal="end">
      <FailureReason v-if="refusal && connectionFailureOf(view?.failure)" class="reason" :error="view?.failure" />
      <div v-else class="lines">
        <p>{{ status || (refusal?.coded ? t(refusal.key) : t("terminal.notOpened")) }}</p>
        <code v-if="refusal?.detail">{{ refusal.detail }}</code>
      </div>
      <AppButton v-if="again" icon="restart" data-terminal="again" @click="relaunch">{{ view?.command === null ? t("terminal.newShell") : t("terminal.again") }}</AppButton>
    </div>
    <div ref="host" class="screen" data-terminal="screen" @paste.capture="onPaste" @copy="onCopy" @mousedown.capture="onMouseDown" @contextmenu.capture="onContextMenu" />
    <MenuList v-if="menu" :key="`${menu.left}:${menu.top}`" :items="menu.items" :label="t('terminal.menu.label')" :left="menu.left" :top="menu.top" data-terminal="menu" @close="closeMenu" @select="runMenu" />
  </div>
</template>

<style>
@import "@xterm/xterm/css/xterm.css" layer(vendor);
</style>

<style scoped>
@layer components {
  .terminal-pane {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  .head {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    min-height: 32px;
    padding: 0 6px 0 12px;
    font-size: 13px;
  }

  .failure {
    flex: 0 1 auto;
    min-width: 0;
    padding: 0 6px;
    border-radius: 4px;
    background: var(--warn-soft);
  }

  .where,
  .failure {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .address,
  .muted {
    color: var(--muted);
  }

  .space {
    flex: 1;
  }

  .note {
    display: flex;
    flex: none;
    align-items: center;
    gap: 12px;
    max-height: 50%;
    padding: 6px 12px;
    overflow: auto;
    background: var(--warn-soft);
    overflow-wrap: anywhere;
  }

  .lines,
  .reason {
    flex: 1;
    min-width: 0;
  }

  code {
    font: 12px var(--mono);
    white-space: pre-wrap;
  }

  .screen {
    flex: 1;
    min-height: 0;
    padding: 6px 0 0 12px;
    overflow: hidden;
    background: #0b1f1a;
  }
}
</style>
