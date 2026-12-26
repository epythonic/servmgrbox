/**
 * Вопросы операций о мастер-пароле и ключе сервера: что сейчас спрошено и как на
 * это отвечают. Задают их ворота вопросов (`shared/lib/question-gate.ts`), по
 * одному; показывает `QuestionDialogs.vue`.
 */
import { computed, shallowRef } from "vue";
import { OperationCancelledError } from "@/shared/lib/operation-queue";
import type { HostKeyMismatch, HostKeyUnknown, Prompts } from "@/shared/lib/question-gate";

/** Что спрошено. `setup` — хранилища ещё нет, и мастер-пароль придумывают. */
type Question =
  | { kind: "unlock"; setup: boolean }
  | { kind: "trust"; key: HostKeyUnknown; serverId: string }
  | { kind: "replace"; key: HostKeyMismatch; serverId: string };

/** Вопрос на экране вместе со способом на него ответить. */
type OpenQuestion = Question & { answer: (agreed: boolean) => void };

/** Вопрос, который сейчас на экране; `null`, если его нет. */
export const openQuestion = shallowRef<OpenQuestion | null>(null);
/** Ждёт ли ответа вопрос операции: навигация тогда заблокирована. */
export const questionOpen = computed(() => openQuestion.value !== null);

/** Показывает вопрос и ждёт ответа. */
function ask(question: Question): Promise<boolean> {
  return new Promise((resolve) => {
    openQuestion.value = {
      ...question,
      answer: (agreed) => {
        openQuestion.value = null;
        resolve(agreed);
      },
    };
  });
}

/** Окна каркаса для ворот вопросов. */
export const prompts: Prompts = {
  async unlock(error) {
    const setup = typeof error === "object" && error !== null && "kind" in error && error.kind === "masterPasswordSetupRequired";
    // Согласие значит, что окно уже отперло хранилище: неверный пароль его не закрывает.
    if (!(await ask({ kind: "unlock", setup }))) throw new OperationCancelledError();
  },
  trustHostKey: (key, serverId) => ask({ kind: "trust", key, serverId }),
  replaceHostKey: (key, serverId) => ask({ kind: "replace", key, serverId }),
};
