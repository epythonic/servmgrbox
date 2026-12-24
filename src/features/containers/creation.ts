/**
 * Форма нового контейнера: что в ней набрано, что в ней неверно и что уходит
 * на сервер. Бэкенд проверяет те же правила ещё раз; здесь они нужны, чтобы
 * назвать ошибку сразу и рядом с полем.
 */
import type { ContainerDraft, RestartPolicy } from "@/shared/api/models";

/** Набранное в форме. Списки набраны по одному значению в строке. */
export interface CreationForm {
  image: string;
  name: string;
  command: string;
  ports: string;
  environment: string;
  volumes: string;
  network: string;
  restartPolicy: RestartPolicy;
  removeOnExit: boolean;
  memory: string;
  cpus: string;
}

/** Создание контейнера, которое идёт или не удалось. */
export interface Creation {
  /** Введённое: с ним окно открывается снова. */
  form: CreationForm;
  running: boolean;
  /** Почему не удалось, абзацами; пусто, пока создание идёт. */
  problem: readonly string[];
}

/** Поле, в котором нашлась ошибка. */
export type CreationField = "image" | "name" | "command" | "ports" | "environment" | "volumes" | "network" | "memory" | "cpus" | "restart";

/** Ошибка поля и значение, к которому она относится. */
export interface CreationProblem {
  field: CreationField;
  value: string;
}

/** Порядок политик в списке. */
export const restartPolicies: readonly RestartPolicy[] = ["no", "unlessStopped", "always", "onFailure"];

/** Пустая форма. */
export function emptyForm(): CreationForm {
  return { image: "", name: "", command: "", ports: "", environment: "", volumes: "", network: "", restartPolicy: "no", removeOnExit: false, memory: "", cpus: "" };
}

/** Набрано ли что-нибудь: закрытие такой формы потеряет текст. */
export function isTouched(form: CreationForm): boolean {
  const { restartPolicy, removeOnExit, ...texts } = form;
  return restartPolicy !== "no" || removeOnExit || Object.values(texts).some((text) => text.trim() !== "");
}

/** Непустые строки поля. У переменных пробелы на краях — часть значения. */
function linesOf(text: string, trim = true): string[] {
  return text.split("\n").map((line) => (trim ? line.trim() : line)).filter((line) => line.trim() !== "");
}

/** Превращает набранное в то, что уходит на сервер. */
export function draftOf(form: CreationForm): ContainerDraft {
  return {
    image: form.image.trim(),
    name: form.name.trim(),
    command: form.command.trim(),
    ports: linesOf(form.ports),
    environment: linesOf(form.environment, false),
    volumes: linesOf(form.volumes),
    network: form.network.trim(),
    restartPolicy: form.restartPolicy,
    removeOnExit: form.removeOnExit,
    memory: form.memory.trim(),
    cpus: form.cpus.trim(),
  };
}

const namePattern = /^[A-Za-z0-9][A-Za-z0-9_.-]*$/;
const imagePattern = /^[A-Za-z0-9][A-Za-z0-9_./:@-]*$/;
/** Порт или диапазон портов. */
const portRange = "\\d{1,5}(?:-\\d{1,5})?";
const portPattern = new RegExp(`^(?:(?:\\[[0-9a-f:]+\\]|\\d+(?:\\.\\d+){3}):)?(?:(?:${portRange})?:)?${portRange}(?:/(?:tcp|udp|sctp))?$`, "i");
const environmentPattern = /^[^\s=-][^\s=]*=/;
const volumePattern = /^[^:-][^:]*:\/[^:]*(?::[^:]*)?$/;
const memoryPattern = /^0*[1-9]\d*[bkmg]?$/i;

/** Закрыты ли кавычки в команде и не кончается ли она обратной чертой. */
function quotesClosed(command: string): boolean {
  let quote = "";
  for (let index = 0; index < command.length; index += 1) {
    const char = command[index];
    if (char === "\\" && quote !== "'") {
      if (index === command.length - 1) return false;
      index += 1;
    } else if (quote) {
      if (char === quote) quote = "";
    } else if (char === "'" || char === '"') {
      quote = char;
    }
  }
  return quote === "";
}

/** Первая ошибка в том, что уходит на сервер; `null`, если ошибок не видно. */
export function problemOf(draft: ContainerDraft): CreationProblem | null {
  if (!imagePattern.test(draft.image)) return { field: "image", value: draft.image };
  if (draft.name && !namePattern.test(draft.name)) return { field: "name", value: draft.name };
  if (!quotesClosed(draft.command)) return { field: "command", value: draft.command };
  const lists = [["ports", draft.ports, portPattern], ["environment", draft.environment, environmentPattern], ["volumes", draft.volumes, volumePattern]] as const;
  for (const [field, values, pattern] of lists) {
    const wrong = values.find((value) => !pattern.test(value));
    if (wrong !== undefined) return { field, value: wrong };
  }
  if (draft.network && !namePattern.test(draft.network)) return { field: "network", value: draft.network };
  if (draft.memory && !memoryPattern.test(draft.memory)) return { field: "memory", value: draft.memory };
  if (draft.cpus && !(/^\d*\.?\d+$/.test(draft.cpus) && Number(draft.cpus) > 0)) return { field: "cpus", value: draft.cpus };
  if (draft.removeOnExit && draft.restartPolicy !== "no") return { field: "restart", value: draft.restartPolicy };
  return null;
}
