/**
 * Действия с контейнерами, образами, томами и сетями: вопрос перед опасным,
 * одно выполнение на сервере и итог словами. Сервер и ресурс запоминаются в
 * момент нажатия: что бы ни открыли потом, действие относится к ним.
 */
import type { Container, ContainerAction, ContainerExec, ContainerOutcome } from "@/shared/api/models";
import { runOperation } from "@/shared/api/operations";
import { i18n } from "@/shared/i18n";
import { describeContainerFailure, isContainerFailure } from "@/shared/lib/container-failure";
import { stateText } from "@/shared/lib/container-state";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import type { Notice } from "@/shared/lib/notice";
import type { SectionTarget } from "@/shared/sections";
import { confirmAction, type ConfirmRequest } from "@/shared/ui/confirm";
import type { ResourceSection } from "./containers";
import { draftOf, type CreationForm } from "./creation";
import { useContainers } from "./store";

/** Ресурс, у которого, кроме создания и удаления, действий нет. */
export type PlainSection = Exclude<ResourceSection, "containers">;

/** Вид ресурса на языке бэкенда. */
export const kinds = { images: "image", volumes: "volume", networks: "network" } as const satisfies Record<PlainSection, string>;

/** Вопрос перед действием с контейнером; `null`, если подтверждения не нужно. */
export function questionFor(container: Container, action: ContainerAction): ConfirmRequest | null {
  if (action !== "stop" && action !== "restart" && action !== "remove") return null;
  const { t } = i18n.global;
  // Контейнер, созданный с `--rm`, после остановки не запустить: его уже нет.
  if (action === "stop" && container.autoRemove) {
    return {
      title: t("containers.confirm.stopRemoveTitle"),
      text: [t("containers.confirm.stopRemoveText", { name: container.name }), t("containers.confirm.stopRemoveStays")],
      confirmLabel: t("containers.confirm.stopRemove"),
      cancelLabel: t("containers.confirm.cancel"),
    };
  }
  return {
    title: t(`containers.confirm.${action}Title`),
    text: [t(`containers.confirm.${action}Text`, { name: container.name })],
    confirmLabel: t(`containers.actions.${action}`),
    cancelLabel: t("containers.confirm.cancel"),
  };
}

/** Абзацы объяснения ошибки: причина по коду, состояние контейнера и сообщение программы как есть. */
export function failureLines(error: unknown): string[] {
  const { t } = i18n.global;
  const failure = describeContainerFailure(error);
  if (!failure.coded) return [failure.detail];
  const container = isContainerFailure(error) ? error.container : null;
  return [
    t(failure.key, failure.params),
    ...(container ? [t("containers.outcome.state", { state: stateText(container) })] : []),
    ...(failure.detail ? [`${t("operations.serverMessage")}: ${failure.detail}`] : []),
  ];
}

/** Что сказать о действии, после которого состояние не прочиталось: оно выполнено, и повторять его нельзя. */
function unreadNotice(name: string, detail: string): Notice {
  const { t } = i18n.global;
  return { text: [t("containers.outcome.unread", { name }), ...(detail ? [`${t("operations.serverMessage")}: ${detail}`] : [])], failed: false };
}

/** Ошибка чтения списка для рамки экрана: причина с кодом уходит в заголовок, а от отказа остаётся сообщение программы. */
export function readFailure(error: unknown): { title: string | null; error: unknown } {
  const failure = describeContainerFailure(error);
  if (!failure.coded) return { title: null, error };
  return { title: i18n.global.t(failure.key, failure.params), error: failure.detail };
}

/**
 * Что сказать о контейнере, который только что запустили; `null` — он
 * работает, и говорить не о чем. Контейнера уже нет, если он удаляет себя сам;
 * тем же кончается и его остановка.
 */
export function startNotice(outcome: ContainerOutcome, name: string): Notice | null {
  const { t } = i18n.global;
  if (outcome.kind === "unknown") return unreadNotice(name, outcome.detail);
  if (outcome.kind === "gone") return { text: [t("containers.outcome.gone", { name })], failed: false };
  const { container } = outcome;
  const code = [t("containers.code", { code: container.exitCode ?? "?" }), ...(container.outOfMemory ? [t("containers.outOfMemory")] : [])].join(", ");
  if (container.state === "restarting") return { text: [t("containers.outcome.looping", { name, code })], failed: true };
  if (container.state !== "exited" && container.state !== "dead") return null;
  if (container.exitCode === 0) return { text: [t("containers.outcome.done", { name })], failed: false };
  return { text: [t("containers.outcome.ended", { name, code })], failed: true };
}

/** Показывает неудачу действия. Отменённое до отправки ничего не изменило, и говорить о нём нечего. */
function showFailure(serverId: string, section: ResourceSection, name: string, error: unknown): void {
  const store = useContainers();
  if (!(error instanceof OperationCancelledError)) store.setNotice(serverId, section, { text: failureLines(error), failed: true });
  else if (error.outcome === "interrupted") store.setNotice(serverId, section, { text: [i18n.global.t("containers.outcome.interrupted", { name })], failed: false });
}

/**
 * Выполняет действие с контейнером: спрашивает, если нужно, отправляет один
 * раз и показывает новое состояние. Отказ на вопрос ничего не отправляет.
 */
export async function runAction(serverId: string, container: Container, action: ContainerAction): Promise<void> {
  const store = useContainers();
  const { id, name } = container;
  if (store.stateOf(serverId).acting.has(id)) return;
  const question = questionFor(container, action);
  if (question && !(await confirmAction(question))) return;
  store.setActing(serverId, id, true);
  store.setNotice(serverId, "containers", null);
  try {
    const after = await runOperation<ContainerOutcome>("run_container_action", { serverId, container: id, action }, { subject: name });
    if (after.kind === "present") store.adopt(serverId, after.container);
    else if (after.kind === "gone") store.drop(serverId, "containers", id);
    if (action === "start" || action === "restart" || (action === "stop" && after.kind === "gone")) store.setNotice(serverId, "containers", startNotice(after, name));
    else if (after.kind === "unknown") store.setNotice(serverId, "containers", unreadNotice(name, after.detail));
  } catch (error) {
    if (isContainerFailure(error)) {
      if (error.container) store.adopt(serverId, error.container);
      else if (error.reason === "notFound") store.drop(serverId, "containers", id);
    }
    showFailure(serverId, "containers", name, error);
  } finally {
    store.setActing(serverId, id, false);
  }
  // Чтение, начатое до действия, вытесняется этим и прежнего состояния не вернёт.
  await store.refresh(serverId, "containers");
}

/**
 * Создаёт и запускает контейнер. Что с созданием сейчас, видно в хранилище:
 * пока образ скачивается, окно могут закрыть и открыть снова, и второй раз то
 * же самое не отправляется. Причина отказа остаётся и на экране, и рядом с
 * введённым.
 */
export async function createContainer(serverId: string, form: CreationForm): Promise<void> {
  const store = useContainers();
  if (store.stateOf(serverId).creation?.running) return;
  const draft = draftOf(form);
  const name = draft.name || draft.image;
  store.setCreation(serverId, { form, running: true, problem: [] });
  store.setNotice(serverId, "containers", null);
  try {
    const created = await runOperation<ContainerOutcome>("create_container", { serverId, draft }, { subject: name });
    const known = created.kind === "present" ? created.container : null;
    if (known) store.adopt(serverId, known);
    store.setNotice(serverId, "containers", startNotice(created, known?.name ?? name));
    store.setCreation(serverId, null);
  } catch (error) {
    showFailure(serverId, "containers", name, error);
    let problem: readonly string[] = [];
    if (!(error instanceof OperationCancelledError)) {
      const left = isContainerFailure(error) ? error.container : null;
      if (left) store.adopt(serverId, left);
      problem = [...failureLines(error), ...(left ? [i18n.global.t("containers.outcome.left", { name: left.name })] : [])];
      store.setNotice(serverId, "containers", { text: problem, failed: true });
    }
    store.setCreation(serverId, { form, running: false, problem });
  }
  await store.refresh(serverId, "containers");
}

/** Удаляет образ, том или сеть после подтверждения. */
export async function removeResource(serverId: string, section: PlainSection, name: string): Promise<void> {
  const store = useContainers();
  const { t } = i18n.global;
  if (store.stateOf(serverId).acting.has(name)) return;
  const agreed = await confirmAction({
    title: t(`containers.confirm.${kinds[section]}Title`),
    text: [t(`containers.confirm.${kinds[section]}Text`, { name })],
    confirmLabel: t("containers.actions.remove"),
    cancelLabel: t("containers.confirm.cancel"),
  });
  if (!agreed) return;
  store.setActing(serverId, name, true);
  store.setNotice(serverId, section, null);
  try {
    await runOperation("remove_container_resource", { serverId, kind: kinds[section], name }, { subject: name });
    store.drop(serverId, section, name);
  } catch (error) {
    if (isContainerFailure(error) && error.reason === "notFound") store.drop(serverId, section, name);
    showFailure(serverId, section, name, error);
  } finally {
    store.setActing(serverId, name, false);
  }
  await store.refresh(serverId, section);
}

/**
 * Создаёт том или сеть. `null` — удалось; иначе абзацы для окна, в котором
 * набрано имя. Те же слова остаются на экране: действие ждёт в очереди за
 * долгой работой, и окно к этому времени могли закрыть.
 */
export async function createResource(serverId: string, section: "volumes" | "networks", name: string): Promise<readonly string[] | null> {
  const store = useContainers();
  let problem: readonly string[] | null = null;
  store.setNotice(serverId, section, null);
  try {
    await runOperation("create_container_resource", { serverId, kind: kinds[section], name }, { subject: name });
  } catch (error) {
    showFailure(serverId, section, name, error);
    problem = error instanceof OperationCancelledError ? [] : failureLines(error);
  }
  await store.refresh(serverId, section);
  return problem;
}

/** Скачивает образ. Окно к этому времени закрыто, поэтому итог остаётся на экране образов. */
export async function pullImage(serverId: string, image: string): Promise<void> {
  const store = useContainers();
  store.setNotice(serverId, "images", null);
  try {
    await runOperation("pull_image", { serverId, image }, { subject: image });
    store.setNotice(serverId, "images", { text: [i18n.global.t("containers.outcome.pulled", { name: image })], failed: false });
  } catch (error) {
    showFailure(serverId, "images", image, error);
  }
  await store.refresh(serverId, "images");
}

/**
 * Готовит терминал внутри контейнера и возвращает, что открыть в разделе
 * «Терминал». `null` — открыть нельзя: причина уже на экране.
 */
export async function prepareTerminal(serverId: string, container: Container): Promise<SectionTarget | null> {
  try {
    const { command } = await runOperation<ContainerExec>("container_exec", { serverId, container: container.id }, { slot: `container-terminal:${serverId}`, subject: container.name });
    return { kind: "terminal", command, title: container.name };
  } catch (error) {
    showFailure(serverId, "containers", container.name, error);
    return null;
  }
}
