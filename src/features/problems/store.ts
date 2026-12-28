/**
 * Проблемы подключённых серверов: что прочитано, что из этого проблема, что
 * пользователь скрыл и о чём ещё не сообщено. Когда читать, решает каркас
 * (`src/app/problem-watch.ts`).
 *
 * Всё принадлежит серверу и его сеансу: после отключения запись стирается, а
 * опоздавший ответ отбрасывается. Скрытое лежит в базе и переживает перезапуск.
 */
import { defineStore } from "pinia";
import { ref, shallowRef, watch } from "vue";
import { getHiddenProblems, setHiddenProblem } from "@/shared/api/backend";
import type { ProblemLevel, ProblemPart, ProblemSignals } from "@/shared/api/models";
import { cancelRead, runOperation } from "@/shared/api/operations";
import { endSessionAfter, isConnected, sessionOf } from "@/shared/api/sessions";
import { connectionFailureOf, isPersonNeeded, needsUser } from "@/shared/lib/connection-failure";
import { errorText } from "@/shared/lib/error-text";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import { reportSaveFailure } from "@/shared/lib/save-failure";
import type { ScreenId } from "@/shared/sections";
import { useMessages } from "./message-store";
import { compareLevels, hasEnded, judgeContainers, judgeSystem, judgeUpdates, nothingKnown, ordered, partOf, placeOf, worstOf, type PartVerdict, type Problem, type Unchecked } from "./rules";
import type { SystemFacts } from "./summary";

/** Части признаков в порядке показа. */
export const parts = ["system", "containers", "updates"] as const satisfies readonly ProblemPart[];

/** Что известно по одной части признаков. */
export interface PartState extends PartVerdict {
  /** Когда она последний раз прочитана удачно, `Date.now()`; `null` — ещё ни разу. */
  readAt: number | null;
  /** Почему не удалось последнее чтение; `null`, если оно удалось. */
  failure: string | null;
}

/** Проблемы одного сервера по частям. Объект каждый раз новый. */
export type ServerProblems = Readonly<Record<ProblemPart, PartState>>;

/** Сообщение о новых критических проблемах сервера. */
export interface ProblemNews {
  /** Меняется вместе с содержимым: по нему сообщение показывают заново. */
  id: number;
  serverId: string;
  keys: readonly string[];
}

const emptyPart: PartState = { ...nothingKnown, readAt: null, failure: null };
const empty: ServerProblems = { system: emptyPart, containers: emptyPart, updates: emptyPart };

/** Ячейка чтения: части одного сервера друг друга не вытесняют. */
const slotOf = (serverId: string, part: ProblemPart): string => `problems-${part}:${serverId}`;

/** Разбирает ответ сервера по правилам его части. */
function judge(signals: ProblemSignals, before: PartState, at: number): PartVerdict {
  if (signals.part === "system") return judgeSystem(signals, before, at);
  return signals.part === "containers" ? judgeContainers(signals, before, at) : judgeUpdates(signals, before, at);
}

export const useProblems = defineStore("problems", () => {
  const messages = useMessages();
  const states = shallowRef<ReadonlyMap<string, ServerProblems>>(new Map());
  /** Скрытое: сервер, ключ проблемы, уровень, с которым её скрыли. */
  const hidden = shallowRef<ReadonlyMap<string, ReadonlyMap<string, ProblemLevel>>>(new Map());
  const news = shallowRef<readonly ProblemNews[]>([]);
  /** Сами частые признаки: из них составляют сводку сервера. */
  const facts = shallowRef<ReadonlyMap<string, SystemFacts>>(new Map());
  /** Открыт ли список в шапке. */
  const listOpen = ref(false);
  let lastNews = 0;

  /** Читает скрытое. Вызывается один раз при запуске. */
  async function load(): Promise<void> {
    const next = new Map<string, Map<string, ProblemLevel>>();
    for (const { serverId, problem, level } of await getHiddenProblems()) next.set(serverId, (next.get(serverId) ?? new Map<string, ProblemLevel>()).set(problem, level));
    hidden.value = next;
  }

  /** Проблемы сервера по частям; `null`, если их ещё не читали. */
  function stateOf(serverId: string): ServerProblems | null {
    return states.value.get(serverId) ?? null;
  }

  /** Последние частые признаки сервера; `null`, если в этом сеансе их ещё не читали. */
  function factsOf(serverId: string): SystemFacts | null {
    return facts.value.get(serverId) ?? null;
  }

  /** Записывает состояние одной части. */
  function put(serverId: string, part: ProblemPart, state: PartState): void {
    states.value = new Map(states.value).set(serverId, { ...(states.value.get(serverId) ?? empty), [part]: state });
  }

  /** Скрыта ли проблема. Ставшая тяжелее — уже нет. */
  function isHidden(serverId: string, { key, level }: Problem): boolean {
    const silenced = hidden.value.get(serverId)?.get(key);
    return silenced !== undefined && compareLevels(level, silenced) <= 0;
  }

  /** Все проблемы сервера по порядку: видимые или скрытые. */
  function list(serverId: string, wantHidden: boolean): Problem[] {
    const state = stateOf(serverId);
    return state ? ordered(parts.flatMap((part) => state[part].problems)).filter((problem) => isHidden(serverId, problem) === wantHidden) : [];
  }

  /** Проблемы сервера, которые показаны. */
  const problemsOf = (serverId: string): Problem[] => list(serverId, false);
  /** Проблемы сервера, которые скрыл пользователь. */
  const hiddenOf = (serverId: string): Problem[] => list(serverId, true);

  /** Что на сервере не проверено. */
  function uncheckedOf(serverId: string): Unchecked[] {
    const state = stateOf(serverId);
    return state ? parts.flatMap((part) => state[part].unchecked) : [];
  }

  /** Проблемы, о которых говорят число и отметки: сведения в них не входят. */
  function pressingOf(serverId: string): Problem[] {
    return problemsOf(serverId).filter(({ level }) => level !== "notice");
  }

  /** Самый тяжёлый уровень сервера для отметки на вкладке; `null` — отмечать нечего. */
  function levelOf(serverId: string): ProblemLevel | null {
    return worstOf(pressingOf(serverId).map(({ level }) => level));
  }

  /** Отметки разделов сервера: самый тяжёлый уровень из ведущих туда проблем. */
  function sectionsOf(serverId: string): ReadonlyMap<ScreenId, ProblemLevel> {
    const marks = new Map<ScreenId, ProblemLevel>();
    // Тяжёлые стоят впереди, поэтому первая проблема раздела и есть его уровень.
    for (const problem of pressingOf(serverId)) {
      const { section } = placeOf(problem);
      if (!marks.has(section)) marks.set(section, problem.level);
    }
    return marks;
  }

  /** Меняет запись о скрытом здесь и в базе. Сбой записи виден пользователю, а до перезапуска действует выбранное. */
  function remember(serverId: string, key: string, level: ProblemLevel | null): void {
    const own = new Map(hidden.value.get(serverId));
    if (level) own.set(key, level);
    else own.delete(key);
    hidden.value = new Map(hidden.value).set(serverId, own);
    void setHiddenProblem(serverId, key, level).catch(reportSaveFailure);
  }

  /** Скрывает проблему, пока она не станет тяжелее или не закончится. */
  function hide(serverId: string, problem: Problem): void {
    remember(serverId, problem.key, problem.level);
    dropNews(serverId, [problem.key]);
    messages.markTopicSeen(serverId, problem.key);
  }

  /** Возвращает скрытую проблему. */
  function unhide(serverId: string, key: string): void {
    remember(serverId, key, null);
  }

  /** Забывает скрытое, которое закончилось или стало тяжелее: в следующий раз оно будет новым. */
  function reviewHidden(serverId: string, part: ProblemPart, state: PartVerdict): void {
    for (const [key, level] of hidden.value.get(serverId) ?? []) {
      if (partOf(key) !== part) continue;
      const problem = state.problems.find((item) => item.key === key);
      if (problem ? compareLevels(problem.level, level) > 0 : hasEnded(key, state)) remember(serverId, key, null);
    }
  }

  /** Убирает сообщение об этих проблемах; без списка — всё сообщение сервера. */
  function dropNews(serverId: string, keys?: readonly string[]): void {
    if (!news.value.some((item) => item.serverId === serverId)) return;
    news.value = news.value.flatMap((item) => {
      if (item.serverId !== serverId) return [item];
      const left = keys ? item.keys.filter((key) => !keys.includes(key)) : [];
      return left.length ? [{ ...item, keys: left }] : [];
    });
  }

  /** Сообщает о критических проблемах, которых раньше не было. Новое добавляется к тому, что ещё на экране. */
  function announce(serverId: string, before: PartVerdict, after: PartVerdict): void {
    const gone = before.problems.filter(({ key }) => !after.problems.some((problem) => problem.key === key && problem.level === "critical")).map(({ key }) => key);
    if (gone.length) dropNews(serverId, gone);
    const fresh = after.problems.filter((problem) => problem.level === "critical" && !isHidden(serverId, problem) && !before.problems.some(({ key, level }) => key === problem.key && level === "critical")).map(({ key }) => key);
    if (!fresh.length) return;
    const shown = news.value.find((item) => item.serverId === serverId)?.keys ?? [];
    lastNews += 1;
    news.value = [...news.value.filter((item) => item.serverId !== serverId), { id: lastNews, serverId, keys: [...shown, ...fresh] }];
  }

  /**
   * Читает часть признаков сервера. Ничего не делает, если сеанс не открыт, и
   * ошибку не бросает: прежнее остаётся, а причина записывается рядом. Вход,
   * который без пользователя не повторить, закрывает сеанс. `unattended` — окна не
   * видно: чтение, которому понадобился бы ответ пользователя, не удаётся.
   */
  async function read(serverId: string, part: ProblemPart, unattended = false): Promise<void> {
    const session = sessionOf(serverId);
    if (session?.state !== "connected") return;
    const openedAt = session.connectedAt;
    const from = Date.now();
    /** Тот же ли сеанс открыт. */
    const current = (): boolean => {
      const now = sessionOf(serverId);
      return now?.state === "connected" && now.connectedAt === openedAt;
    };
    try {
      const signals = await runOperation<ProblemSignals>("read_problem_signals", { serverId, part, unattended }, { slot: slotOf(serverId, part), background: true });
      if (!current()) return;
      const before = (stateOf(serverId) ?? empty)[part];
      const at = Date.now();
      const after = judge(signals, before, at);
      put(serverId, part, { ...after, readAt: at, failure: null });
      if (signals.part === "system") facts.value = new Map(facts.value).set(serverId, { signals, at });
      reviewHidden(serverId, part, after);
      announce(serverId, before, after);
      messages.onRead({ serverId, part, before, after, isHidden: (problem) => isHidden(serverId, problem), at });
    } catch (error) {
      if (!current()) return;
      if (isPersonNeeded(error)) {
        messages.onSilence(serverId, { from, at: Date.now() }, true);
        return;
      }
      const step = connectionFailureOf(error)?.step;
      if (step && needsUser(step)) messages.onRejection(serverId, Date.now());
      else if (step) messages.onSilence(serverId, { from, at: Date.now() }, false);
      if (endSessionAfter(serverId, error) || error instanceof OperationCancelledError) return;
      put(serverId, part, { ...(stateOf(serverId) ?? empty)[part], failure: errorText(error) });
    }
  }

  /** Бросает идущие чтения сервера. */
  function stop(serverId: string): void {
    for (const part of parts) cancelRead(slotOf(serverId, part));
  }

  // Сеанс закрыт: известное о сервере устарело, следующий сеанс начинает с пустого места.
  watch(
    () => [...states.value.keys()].filter((serverId) => !isConnected(serverId)),
    (closed) => {
      if (!closed.length) return;
      const [nextStates, nextFacts] = [new Map(states.value), new Map(facts.value)];
      for (const serverId of closed) {
        nextStates.delete(serverId);
        nextFacts.delete(serverId);
        dropNews(serverId);
      }
      states.value = nextStates;
      facts.value = nextFacts;
    },
    { flush: "sync" },
  );

  return { news, listOpen, load, stateOf, factsOf, problemsOf, hiddenOf, uncheckedOf, pressingOf, levelOf, sectionsOf, hide, unhide, dropNews, read, stop };
});
