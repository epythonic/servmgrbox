/**
 * Что оборвётся, если закрыть соединения серверов или всё приложение: действия и
 * передачи, туннели, программы в терминалах. Один вопрос на всё, сколько бы
 * серверов ни затронуло.
 */
import { useSweep } from "@/features/inventory/sweep-store";
import { useServers } from "@/features/servers/store";
import { useTunnels } from "@/features/tunnels/store";
import { dropQueuedOperations, operations, workOf } from "@/shared/api/operations";
import { isConnected } from "@/shared/api/sessions";
import { releaseSystem } from "@/shared/api/window";
import { i18n } from "@/shared/i18n";
import { isRemoteCommand, type Operation } from "@/shared/lib/operation-queue";
import { hasUnsavedWork } from "@/shared/lib/navigation-lock";
import { confirmAction, openConfirm } from "@/shared/ui/confirm";
import { useDock } from "./dock";

/** Что пользователь потеряет. */
export interface Losses {
  /** Абзацы вопроса; пусто, если терять нечего. */
  text: string[];
  /** Есть незаконченная работа, а не одни туннели. */
  unfinished: boolean;
}

/** Название операции вместе с тем, над чем она: «Отправка на сервер · site.tar». */
function titleOf({ command, subject }: Operation): string {
  const name = isRemoteCommand(command) ? i18n.global.t(`operations.names.${command}`) : command;
  return subject ? `${name} · ${subject}` : name;
}

/** Работающие туннели этих серверов; имя сервера подставляет `named`. */
function tunnelsOf(serverIds: readonly string[], named: (serverId: string, name: string) => string): string[] {
  return serverIds.flatMap((serverId) => useTunnels().activeOf(serverId).map((name) => named(serverId, name)));
}

/** Собирает, что оборвётся на этих серверах. Если их несколько, у каждого имени стоит сервер. */
export async function lossesOf(serverIds: readonly string[]): Promise<Losses> {
  const { t } = i18n.global;
  // Ответ терминалов идёт до двух секунд, и за это время могли начать новое
  // действие: остальное смотрят после него.
  const programs = await useDock().losses(({ serverId }) => serverIds.includes(serverId));
  const work = serverIds.flatMap((serverId) => workOf(serverId));
  const named = (serverId: string, name: string): string => (serverIds.length > 1 ? `${name} (${useServers().nameOf(serverId)})` : name);
  const tunnels = tunnelsOf(serverIds, named);
  const names = (state: Operation["state"]): string => work
    .filter((operation) => operation.state === state)
    .map((operation) => named(operation.serverId ?? "", titleOf(operation)))
    .join(", ");
  const [running, queued] = [names("running"), names("queued")];
  return {
    text: [
      ...(running ? [t("operations.confirmLeave.running", { names: running })] : []),
      ...(queued ? [t("operations.confirmLeave.queued", { names: queued })] : []),
      ...(tunnels.length ? [t("operations.confirmLeave.tunnels", { names: tunnels.join(", ") }, tunnels.length)] : []),
      ...programs,
      ...(work.length ? [t("operations.confirmLeave.text")] : []),
    ],
    unfinished: work.length > 0 || programs.length > 0,
  };
}

/** Спрашивает, можно ли отключиться от сервера. `false` — пользователь остался. */
export async function mayLeave(serverId: string, confirmLabel: string): Promise<boolean> {
  const { t } = i18n.global;
  const { text, unfinished } = await lossesOf([serverId]);
  if (!text.length) return true;
  return confirmAction({
    title: t(unfinished ? "operations.confirmLeave.title" : "operations.confirmLeave.tunnelsTitle", { server: useServers().nameOf(serverId) }),
    text,
    confirmLabel,
    cancelLabel: t("operations.confirmLeave.stay"),
  });
}

/**
 * Отменяет ожидающие действия серверов, чьи соединения согласились закрыть.
 * Делать это нужно до изменения: пока оно идёт, текущее действие может
 * закончиться, и следующее ушло бы по уже новому адресу.
 */
export function abandonWork(serverIds: readonly string[]): void {
  for (const serverId of serverIds) dropQueuedOperations(serverId);
}

/**
 * Спрашивает, можно ли сделать то, из-за чего закроются соединения этих серверов:
 * сохранить настройки (`confirmChange`) или перейти на ключ (`confirmSwitch`).
 */
export async function mayChange(serverIds: readonly string[], words: "confirmChange" | "confirmSwitch" = "confirmChange"): Promise<boolean> {
  const { t } = i18n.global;
  const { text } = await lossesOf(serverIds);
  if (!text.length) return true;
  const agreed = await confirmAction({
    title: t(`servers.${words}.title`),
    text: [t(`servers.${words}.text`, { names: serverIds.map(useServers().nameOf).join(", ") }, serverIds.length), ...text],
    confirmLabel: t(`servers.${words}.confirm`),
    cancelLabel: t(`servers.${words}.stay`),
  });
  if (agreed) abandonWork(serverIds);
  return agreed;
}

/** Сколько подключённых серверов назвать по имени: вопрос должен помещаться в наименьшее окно. */
const namedServers = 5;

/** Что открыто в приложении, когда его закрывают. Имена уже с серверами. */
export interface OpenWork {
  /** Набранный и не сохранённый текст. */
  unsaved: boolean;
  /** Идущие действия и передачи. */
  running: readonly string[];
  /** Действия и передачи, которые ждут очереди: они не начнутся. */
  queued: readonly string[];
  /** Готовые слова о программах в терминалах. */
  programs: readonly string[];
  tunnels: readonly string[];
  /** Идёт обновление описи всех серверов. */
  sweeping: boolean;
  /** Подключённые серверы. */
  connected: readonly string[];
}

/**
 * О чём спросить перед закрытием приложения; пусто — закрывать сразу. Важное стоит
 * первым. Выход из системы (`bySystem`) одни подключения и обход не задерживают:
 * забытое приложение не должно мешать выключить компьютер.
 */
export function closingQuestion({ unsaved, running, queued, programs, tunnels, sweeping, connected }: OpenWork, bySystem: boolean): string[] {
  const { t } = i18n.global;
  const losses = [
    ...(unsaved ? [t("operations.confirmQuit.unsaved")] : []),
    ...(running.length ? [t("operations.confirmQuit.text", { names: running.join(", ") })] : []),
    ...(queued.length ? [t("operations.confirmQuit.queued", { names: queued.join(", ") })] : []),
    ...programs,
    ...(tunnels.length ? [t("operations.confirmLeave.tunnels", { names: tunnels.join(", ") }, tunnels.length)] : []),
  ];
  if (bySystem && !losses.length) return [];
  const rest = connected.length - namedServers;
  const names = connected.slice(0, namedServers).join(", ");
  return [
    ...losses,
    ...(sweeping ? [t("operations.confirmQuit.sweep")] : []),
    ...(connected.length ? [rest > 0 ? t("operations.confirmQuit.connectedMore", { names, count: rest }, rest) : t("operations.confirmQuit.connected", { names }, connected.length)] : []),
  ];
}

/** Собирает, что открыто сейчас. Чтения закрытию не мешают. */
async function openWork(): Promise<OpenWork> {
  const servers = useServers();
  const named = (serverId: string | undefined, name: string): string => (serverId === undefined ? name : `${name} (${servers.nameOf(serverId)})`);
  // Ответ терминалов идёт до двух секунд: остальное смотрят после него, чтобы не пропустить новое.
  const programs = await useDock().losses(() => true);
  const ids = servers.list.map(({ id }) => id);
  const work = (wanted: Operation["state"]): string[] => operations.value.active.filter(({ state, kind }) => state === wanted && kind !== "read").map((operation) => named(operation.serverId, titleOf(operation)));
  return {
    unsaved: hasUnsavedWork(),
    running: work("running"),
    queued: work("queued"),
    programs,
    tunnels: tunnelsOf(ids, named),
    sweeping: useSweep().busy,
    connected: ids.filter(isConnected).map(servers.nameOf),
  };
}

/** Идущее закрытие: ответ на него и окно вопроса, если оно уже показано. */
let closing: { bySystem: boolean; answer: Promise<boolean>; shown: typeof openConfirm.value } | null = null;

/** Спрашивает о том, что открыто; без вопроса соглашается, если спрашивать не о чем. */
async function askToClose(): Promise<boolean> {
  const { t } = i18n.global;
  const open = await openWork();
  // Пока узнавали, закрыться могла попросить и система.
  const text = closingQuestion(open, closing?.bySystem ?? false);
  if (!text.length) return true;
  const answer = confirmAction({
    title: t("operations.confirmQuit.title"),
    text,
    confirmLabel: t(open.unsaved ? "operations.confirmQuit.quitLosing" : "operations.confirmQuit.quit"),
    cancelLabel: t("operations.confirmQuit.stay"),
  });
  if (closing) {
    closing.shown = openConfirm.value;
    // Иначе за забытым вопросом система не передала бы просьбу о выключении.
    if (!closing.bySystem) void releaseSystem();
  }
  return answer;
}

/**
 * Можно ли закрыть приложение. Вопрос один на всё, что открыто, и на все просьбы,
 * пока на него не ответили. Чем кончится действие, прерванное закрытием, уже никто
 * не узнает.
 *
 * Забытый вопрос об одних подключениях не задерживает выключение: на просьбу
 * системы он соглашается сам, если терять по-прежнему нечего.
 */
export function mayClose(bySystem: boolean): Promise<boolean> {
  if (!closing) {
    const started = { bySystem, answer: Promise.resolve(false), shown: null };
    closing = started;
    started.answer = askToClose().finally(() => { closing = null; });
    return started.answer;
  }
  const { answer, shown } = closing;
  closing.bySystem ||= bySystem;
  if (shown && !closing.bySystem) void releaseSystem();
  if (bySystem && shown) {
    void openWork().then((open) => {
      if (!closingQuestion(open, true).length && openConfirm.value === shown) shown.answer(true);
    });
  }
  return answer;
}
