/**
 * Вопросы, без ответа на которые команда не дойдёт до сервера: мастер-пароль
 * хранилища и ключ сервера.
 *
 * Операций несколько, а окно с вопросом одно, поэтому вопросы проходят через
 * одни ворота: по одному, и на вопрос, на который пользователь уже ответил,
 * второй раз не спрашивают. Команда повторяется только после таких ошибок: они
 * возникают при подключении, то есть до того, как на сервере что-то выполнено.
 */
import { OperationCancelledError } from "./operation-queue";

/**
 * Пользователь отказался отвечать на вопрос. Для большинства это та же отмена,
 * но сама собой команда теперь не удастся: без ответа к серверу не
 * подключиться, а повтор задал бы тот же вопрос.
 */
export class QuestionRefusedError extends OperationCancelledError {
  constructor() {
    super();
    this.name = "QuestionRefusedError";
  }
}

/** Сервер встречен впервые: его ключа нет в `~/.ssh/known_hosts`. */
export interface HostKeyUnknown {
  host: string;
  port: number;
  keyType: string;
  fingerprint: string;
}

/** Ключ сервера не совпал с записанным. */
export interface HostKeyMismatch {
  host: string;
  port: number;
  keyType: string;
  oldFingerprints: string[];
  newFingerprint: string;
}

/** Окна с вопросами. Их даёт тот, кто умеет показывать окна. */
export interface Prompts {
  /**
   * Просит мастер-пароль и отпирает хранилище. Отклоняется
   * `OperationCancelledError`, если пользователь отказался.
   */
  unlock: (error: unknown) => Promise<void>;
  /** Спрашивает, доверять ли новому ключу сервера. */
  trustHostKey: (question: HostKeyUnknown, serverId: string) => Promise<boolean>;
  /** Спрашивает, заменить ли прежний ключ сервера новым. */
  replaceHostKey: (question: HostKeyMismatch, serverId: string) => Promise<boolean>;
}

/** Что воротам нужно от внешнего мира. */
export interface GateDependencies extends Prompts {
  /** Записывает ключ, которому пользователь согласился доверять. */
  acceptHostKey: (serverId: string, question: HostKeyUnknown) => Promise<void>;
  /** Заменяет записанный ключ тем, с которым пользователь согласился. */
  replaceKnownHostKey: (serverId: string, question: HostKeyMismatch) => Promise<void>;
}

/** Вопрос, которого требует ошибка бэкенда. */
type Question =
  | { type: "credentials"; key: string }
  | { type: "unknown"; key: string; unknown: HostKeyUnknown }
  | { type: "mismatch"; key: string; mismatch: HostKeyMismatch };

/** Читает поле ошибки бэкенда; `undefined`, если ошибка не объект или поля нет. */
function field(error: unknown, name: string): unknown {
  return typeof error === "object" && error !== null && name in error ? Object.getOwnPropertyDescriptor(error, name)?.value : undefined;
}

/** Данные вопроса о незнакомом ключе; `null`, если ошибка не об этом или неполная. */
function hostKeyUnknown(error: unknown): HostKeyUnknown | null {
  const [host, port, keyType, fingerprint] = ["host", "port", "keyType", "fingerprint"].map((name) => field(error, name));
  if (field(error, "kind") !== "hostKeyUnknown") return null;
  if (typeof host !== "string" || typeof port !== "number" || typeof keyType !== "string" || typeof fingerprint !== "string") return null;
  return { host, port, keyType, fingerprint };
}

/** Данные вопроса об изменившемся ключе; `null`, если ошибка не об этом или неполная. */
function hostKeyMismatch(error: unknown): HostKeyMismatch | null {
  const [host, port, keyType, newFingerprint, old] = ["host", "port", "keyType", "newFingerprint", "oldFingerprints"].map((name) => field(error, name));
  if (field(error, "kind") !== "hostKeyMismatch") return null;
  if (typeof host !== "string" || typeof port !== "number" || typeof keyType !== "string" || typeof newFingerprint !== "string") return null;
  const oldFingerprints = Array.isArray(old) ? old.filter((item): item is string => typeof item === "string") : [];
  return { host, port, keyType, newFingerprint, oldFingerprints };
}

/** Что спросить у пользователя, чтобы повторить команду; `null`, если повтор не поможет. */
function questionOf(error: unknown, mayUnlock: boolean): Question | null {
  const kind = field(error, "kind");
  if (mayUnlock && (kind === "masterPasswordRequired" || kind === "masterPasswordSetupRequired")) return { type: "credentials", key: "credentials" };
  const unknown = hostKeyUnknown(error);
  if (unknown) return { type: "unknown", key: ["unknown", unknown.host, unknown.port, unknown.fingerprint].join(" "), unknown };
  const mismatch = hostKeyMismatch(error);
  if (mismatch) return { type: "mismatch", key: ["mismatch", mismatch.host, mismatch.port, mismatch.newFingerprint].join(" "), mismatch };
  return null;
}

/** Ворота вопросов. */
export interface QuestionGate {
  /**
   * Вызывает команду и, если ей не хватило ответа пользователя, спрашивает и
   * повторяет. Отказ пользователя — `QuestionRefusedError`. `wanted` отвечает,
   * нужен ли ещё результат: если нет, вопрос не задаётся, а ошибка —
   * `OperationCancelledError`.
   */
  attempt: <T>(call: () => Promise<T>, serverId?: string, wanted?: () => boolean) => Promise<T>;
}

/** Создаёт ворота. */
export function createQuestionGate(dependencies: GateDependencies): QuestionGate {
  /** Очередь к окну: следующий вопрос ждёт конца предыдущего. */
  let turn: Promise<void> = Promise.resolve();
  let waiting = 0;
  /** Сколько вопросов получили ответ. Рост значит, что ждавшей команде стоит попробовать снова, не спрашивая. */
  let answers = 0;
  /** Вопросы, на которые пользователь ответил отказом, пока очередь к окну не опустела. */
  const refused = new Set<string>();

  /** Выполняет задачу, когда освободится окно. */
  function inTurn(task: () => Promise<void>): Promise<void> {
    waiting += 1;
    const result = turn.then(task);
    turn = result.then(() => undefined, () => undefined).then(() => {
      waiting -= 1;
      // Очередь опустела: следующий вопрос — уже новая попытка пользователя.
      if (waiting === 0) refused.clear();
    });
    return result;
  }

  return {
    async attempt(call, serverId, wanted = () => true) {
      /** Ключи, которые эта попытка уже записала с согласия пользователя. */
      const agreed = new Set<string>();
      let mayUnlock = true;
      for (;;) {
        const answersBefore = answers;
        let error: unknown;
        try {
          return await call();
        } catch (caught) {
          error = caught;
        }
        const question = questionOf(error, mayUnlock);
        if (!question) throw error;
        await inTurn(async () => {
          if (!wanted()) throw new OperationCancelledError();
          if (refused.has(question.key)) throw new QuestionRefusedError();
          // Пока команда ждала окна, на чей-то вопрос ответили: возможно, это был и её вопрос.
          if (answers !== answersBefore) return;
          if (question.type === "credentials") {
            try {
              await dependencies.unlock(error);
            } catch (unlockError) {
              if (!(unlockError instanceof OperationCancelledError)) throw unlockError;
              refused.add(question.key);
              throw new QuestionRefusedError();
            }
            // Второй раз о пароле эта попытка не спрашивает: хранилище уже отперто.
            mayUnlock = false;
            answers += 1;
            return;
          }
          if (!serverId) throw error;
          // За промежуточным сервером стоит следующий, и у каждого свой ключ, поэтому
          // вопросов может быть несколько. Повторный вопрос о том же ключе значит, что
          // согласие не помогло: спрашивать снова нет смысла.
          const { host, port } = question.type === "unknown" ? question.unknown : question.mismatch;
          if (agreed.has(question.key)) throw new Error(`The host key of ${host}:${port} was saved, but it is still not trusted. Check ~/.ssh/known_hosts.`);
          const accepted = question.type === "unknown"
            ? await dependencies.trustHostKey(question.unknown, serverId)
            : await dependencies.replaceHostKey(question.mismatch, serverId);
          if (!accepted) {
            refused.add(question.key);
            throw new QuestionRefusedError();
          }
          if (question.type === "unknown") await dependencies.acceptHostKey(serverId, question.unknown);
          else await dependencies.replaceKnownHostKey(serverId, question.mismatch);
          agreed.add(question.key);
          answers += 1;
        });
        // Пока окно было открыто, операцию могли отменить в списке. Ответ на вопрос
        // остаётся в силе, но саму команду повторять уже нельзя.
        if (!wanted()) throw new OperationCancelledError();
      }
    },
  };
}
