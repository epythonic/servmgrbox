/**
 * Действия с проектом Compose и его службами: что изменится, вопрос, одно
 * выполнение на сервере и итог словами. Сервер и проект запоминаются в момент
 * нажатия: что бы ни открыли потом, действие относится к ним.
 */
import type { ComposeAction, ComposeActionRequest, ComposeChanges, ComposeOutcome, ComposeProfile, ComposeProject, Container, ContainerExec } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeComposeFailure, isComposeFailure } from "@/shared/lib/compose-failure";
import { describeContainerFailure } from "@/shared/lib/container-failure";
import { inTrouble, isAlive } from "@/shared/lib/container-state";
import type { Notice } from "@/shared/lib/notice";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import type { SectionTarget } from "@/shared/sections";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import { containersOf, type ProjectRow, type ServiceAction, type ServiceRow } from "./projects";
import { useCompose } from "./store";

/** Действие, перед которым показано, что изменят файлы проекта. */
interface Application {
  action: "up" | "scale";
  service?: string;
  replicas?: number;
}

/** Причина словами и сообщение программы: коды бывают и у проекта, и у его контейнера. */
function describe(error: unknown): { reason: string | null; detail: string } {
  const { t } = i18n.global;
  const compose = describeComposeFailure(error);
  if (compose.coded) return { reason: t(compose.key, compose.params), detail: compose.detail };
  const container = describeContainerFailure(error);
  return container.coded ? { reason: t(container.key, container.params), detail: container.detail } : { reason: null, detail: container.detail };
}

/** Абзацы объяснения ошибки: причина по коду и сообщение программы как есть. */
export function failureLines(error: unknown): string[] {
  const { reason, detail } = describe(error);
  if (reason === null) return [detail];
  return [reason, ...(detail ? [`${i18n.global.t("operations.serverMessage")}: ${detail}`] : [])];
}

/** Ошибка чтения списка для рамки экрана: причина с кодом уходит в заголовок, а от отказа остаётся сообщение программы. */
export function readFailure(error: unknown): { title: string | null; error: unknown } {
  const { reason, detail } = describe(error);
  return reason === null ? { title: null, error } : { title: reason, error: detail };
}

/** Что изменит применение файлов, абзацами. `started` — у проекта уже есть контейнеры. */
export function changeLines(changes: ComposeChanges, started: boolean): string[] {
  const { t } = i18n.global;
  /** Абзац о службах; без служб его нет. */
  const line = (kind: "created" | "recreated" | "reduced" | "unlisted"): string[] => (changes[kind].length ? [t(`compose.changes.${kind}`, { names: changes[kind].join(", ") })] : []);
  return [
    ...(!changes.predictable && started ? [t("compose.changes.unpredictable")] : []),
    ...line("recreated"), ...line("created"), ...line("reduced"), ...line("unlisted"),
  ];
}

/** Изменения, которые относятся к этому действию: смена числа копий задевает только свою службу, и о числе пользователь сказал сам. */
function relevant(changes: ComposeChanges, { action, service }: Application): ComposeChanges {
  if (action === "up") return changes;
  return { predictable: changes.predictable, recreated: changes.recreated.filter((name) => name === service), created: [], reduced: [], unlisted: [] };
}

/** Вопрос перед применением файлов; `null`, если ничего не создаётся и не пересоздаётся. */
export function applicationQuestion(row: ProjectRow, application: Application, changes: ComposeChanges): ConfirmRequest | null {
  const { t } = i18n.global;
  const own = relevant(changes, application);
  const started = row.running !== null;
  if (started && own.predictable && !own.created.length && !own.recreated.length && !own.reduced.length) return null;
  const name = application.service ?? row.name;
  const title = application.action === "scale" ? "compose.confirm.scaleTitle" : started ? "compose.confirm.upTitle" : "compose.confirm.upNewTitle";
  return {
    title: t(title, { name }),
    text: [...changeLines(own, started), ...(own.created.length ? [t("compose.confirm.images")] : [])],
    confirmLabel: t(application.action === "scale" ? "compose.scale.submit" : started ? "compose.actions.up" : "compose.actions.upNew"),
    cancelLabel: t("compose.confirm.cancel"),
  };
}

/** Вопрос перед остальными действиями; `null`, если подтверждения не нужно. */
export function questionFor(row: ProjectRow, action: ComposeAction, built: readonly string[]): ConfirmRequest | null {
  if (action !== "stop" && action !== "restart" && action !== "down" && action !== "rebuild") return null;
  const { t } = i18n.global;
  const params = { name: row.name, names: built.join(", ") };
  return {
    title: t(`compose.confirm.${action}Title`, params),
    text: [t(`compose.confirm.${action}Text`, params)],
    confirmLabel: t(`compose.actions.${action}`),
    cancelLabel: t("compose.confirm.cancel"),
  };
}

/** Код завершения словами. */
function codeOf(container: Container): string {
  const { t } = i18n.global;
  return [t("containers.code", { code: container.exitCode ?? "?" }), ...(container.outOfMemory ? [t("containers.outOfMemory")] : [])].join(", ");
}

/** Службы, которые запустились и упали. Копии одной службы названы один раз. */
export function fallenLines(project: ComposeProject, only: string | undefined): string[] {
  const { t } = i18n.global;
  return project.services.filter((service) => only === undefined || service.name === only).flatMap(({ name, containers }) => {
    const fallen = containers.find((item) => inTrouble(item) && item.state !== "running");
    if (!fallen) return [];
    return [t(fallen.state === "restarting" ? "compose.outcome.looping" : "compose.outcome.ended", { name, code: codeOf(fallen) })];
  });
}

/**
 * Контейнеры, которые остались после остановки или удаления. podman-compose
 * знает только столько копий, сколько названо в файлах, и лишних не трогает.
 */
function leftBehind(outcome: ComposeOutcome, { action, service }: ComposeActionRequest): string[] {
  if (outcome.kind !== "present" || (action !== "stop" && action !== "down")) return [];
  return outcome.project.services
    .filter((item) => service === undefined || item.name === service)
    .flatMap((item) => item.containers)
    .filter((item) => action === "down" || isAlive(item))
    .map((item) => item.name);
}

/** Что сказать об удавшемся действии; `null` — всё видно по состоянию. */
export function outcomeNotice(outcome: ComposeOutcome, request: ComposeActionRequest, name: string): Notice | null {
  const { t } = i18n.global;
  if (outcome.kind === "unknown") {
    return { text: [t("compose.outcome.unread", { name }), ...(outcome.detail ? [`${t("operations.serverMessage")}: ${outcome.detail}`] : [])], failed: false };
  }
  const { action, service } = request;
  const left = leftBehind(outcome, request).join(", ");
  if (left) return { text: [t(action === "down" ? "compose.outcome.notRemoved" : "compose.outcome.notStopped", { name, names: left })], failed: true };
  if (action === "down") return { text: [t("compose.outcome.down", { name })], failed: false };
  if (action === "pull") return { text: [t("compose.outcome.pulled", { name })], failed: false };
  const fallen = outcome.kind === "present" && action !== "stop" ? fallenLines(outcome.project, service) : [];
  if (fallen.length) return { text: fallen, failed: true };
  return action === "up" || action === "rebuild" ? { text: [t("compose.outcome.applied", { name })], failed: false } : null;
}

/** Показывает неудачу. Отменённое до отправки ничего не изменило, и говорить о нём нечего. */
function showFailure(serverId: string, name: string, error: unknown): void {
  const store = useCompose();
  if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, { text: failureLines(error), failed: true });
  else if (error.outcome === "interrupted") store.setNotice(serverId, { text: [i18n.global.t("compose.outcome.interrupted", { name })], failed: false });
}

/**
 * Отправляет действие один раз и показывает итог. Возвращает новые изменения,
 * если бэкенд ничего не выполнил, потому что файлы стали другими.
 */
async function send(serverId: string, row: ProjectRow, request: ComposeActionRequest): Promise<ComposeChanges | null> {
  const store = useCompose();
  const subject = request.service ? `${row.name} · ${request.service}` : row.name;
  store.setNotice(serverId, null);
  // Поиск файлов идёт по соединению для долгой работы: действие ждало бы его конца.
  store.stopSearch(serverId);
  try {
    const outcome = await runOperation<ComposeOutcome>("run_compose_action", { serverId, request }, { subject });
    if (outcome.kind === "present") store.adopt(serverId, outcome.project);
    else if (outcome.kind === "gone" && row.running) store.drop(serverId, row.running.name);
    store.setNotice(serverId, outcomeNotice(outcome, request, subject));
  } catch (error) {
    if (isComposeFailure(error)) {
      if (error.project) store.adopt(serverId, error.project);
      if (error.reason === "changed" && error.changes && store.isWatched(serverId)) return error.changes;
    }
    showFailure(serverId, subject, error);
  }
  return null;
}

/** Ведёт действие от вопроса до итога: второе с тем же проектом в это время не начнётся. */
async function act(serverId: string, row: ProjectRow, work: () => Promise<void>): Promise<void> {
  const store = useCompose();
  if (store.isActing(serverId, row)) return;
  store.setActing(serverId, row, true);
  try {
    await work();
  } finally {
    store.setActing(serverId, row, false);
  }
  await store.refresh(serverId);
}

/**
 * Применяет файлы ко всему проекту или меняет число копий службы. Что
 * изменится, читается заново перед вопросом: показанное могло устареть. Если
 * файлы изменили и после вопроса, он задаётся ещё раз.
 */
async function applyFiles(serverId: string, row: ProjectRow, application: Application): Promise<void> {
  const store = useCompose();
  store.setNotice(serverId, null);
  let changes: ComposeChanges;
  try {
    const profile = await runOperation<ComposeProfile>("read_compose_project", { serverId, target: row.target }, { slot: `compose-check:${serverId}`, subject: row.name });
    store.setProfile(serverId, row.key, profile, null);
    ({ changes } = profile);
  } catch (error) {
    // Причину показывает страница проекта, если она ещё открыта; второй раз над ней она не нужна.
    const onPage = store.stateOf(serverId).open?.key === row.key && !(error instanceof OperationCancelledError);
    if (onPage) store.setProfile(serverId, row.key, null, error);
    else showFailure(serverId, row.name, error);
    return;
  }
  // Пока файлы читались, могли уйти на другой экран: вопрос там был бы не к месту.
  while (store.isWatched(serverId)) {
    const question = applicationQuestion(row, application, changes);
    const waiting = containersOf(row.running).some((item) => item.state === "exited" || item.state === "created");
    if (!question && application.action === "up" && !waiting) {
      store.setNotice(serverId, { text: [i18n.global.t("compose.outcome.nothing", { name: row.name })], failed: false });
      return;
    }
    if (question && !(await confirmAction(question))) return;
    const own = relevant(changes, application);
    const agreed = [...own.recreated, ...own.reduced];
    const next = await send(serverId, row, { target: row.target, ...application, agreed });
    if (!next) return;
    changes = next;
  }
}

/** Выполняет действие со всем проектом. Отказ на вопрос ничего не отправляет. */
export function runProjectAction(serverId: string, row: ProjectRow, action: Exclude<ComposeAction, "scale">): Promise<void> {
  return act(serverId, row, async () => {
    if (action === "up") return applyFiles(serverId, row, { action });
    const built = useCompose().stateOf(serverId).profile?.services.filter((service) => service.built).map((service) => service.name) ?? [];
    const question = questionFor(row, action, built);
    if (question && !(await confirmAction(question))) return;
    await send(serverId, row, { target: row.target, action, agreed: [] });
  });
}

/** Запускает, останавливает или перезапускает одну службу. */
export function runServiceAction(serverId: string, row: ProjectRow, service: string, action: ServiceAction): Promise<void> {
  return act(serverId, row, async () => {
    const { t } = i18n.global;
    const agreed = action === "start" || await confirmAction({
      title: t(`compose.confirm.${action}ServiceTitle`, { name: service }),
      text: [t(`compose.confirm.${action}ServiceText`, { name: service })],
      confirmLabel: t(`compose.actions.${action}`),
      cancelLabel: t("compose.confirm.cancel"),
    });
    if (agreed) await send(serverId, row, { target: row.target, action, service, agreed: [] });
  });
}

/** Задаёт число копий одной службы. */
export function scaleService(serverId: string, row: ProjectRow, service: string, replicas: number): Promise<void> {
  return act(serverId, row, () => applyFiles(serverId, row, { action: "scale", service, replicas }));
}

/** Работающий контейнер службы: в нём открывается терминал. */
export function runningCopy(service: ServiceRow): Container | null {
  return service.containers.find((item) => item.state === "running") ?? null;
}

/**
 * Готовит терминал внутри контейнера службы и возвращает, что открыть в разделе
 * «Терминал». `null` — открыть нельзя: причина уже на экране.
 */
export async function prepareTerminal(serverId: string, container: Container): Promise<SectionTarget | null> {
  try {
    const { command } = await runOperation<ContainerExec>("container_exec", { serverId, container: container.id }, { slot: `compose-terminal:${serverId}`, subject: container.name });
    return { kind: "terminal", command, title: container.name };
  } catch (error) {
    showFailure(serverId, container.name, error);
    return null;
  }
}
