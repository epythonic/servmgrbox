/**
 * Справка: открыта ли панель, что в ней показано и куда вернуться. Статьи языка
 * загружаются при первом открытии. После перезапуска справка закрыта: это
 * разовый вопрос, а не рабочее место.
 */
import { defineStore } from "pinia";
import { ref, shallowRef } from "vue";
import type { Language } from "@/shared/api/models";
import { errorText } from "@/shared/lib/error-text";
import type { ArticleId, Articles } from "./article";

/** Что показано в панели и где остановилось чтение. Без статьи показано оглавление. */
export interface HelpPlace {
  article: ArticleId | null;
  scroll: number;
}

/** Статьи каждого языка: отдельные части сборки. */
const sources: Record<Language, () => Promise<{ articles: Articles }>> = {
  ru: () => import("./articles/ru"),
  en: () => import("./articles/en"),
};

export const useHelp = defineStore("help", () => {
  const open = ref(false);
  const place = shallowRef<HelpPlace>({ article: null, scroll: 0 });
  /** Откуда пришли, от первого места к последнему. */
  const history = shallowRef<readonly HelpPlace[]>([]);
  const loaded = shallowRef<Partial<Record<Language, Articles>>>({});
  /** Почему статьи не загрузились; `null`, если причины нет. */
  const failure = ref<string | null>(null);

  /** Загружает статьи языка, если их ещё нет. Ошибку не бросает: её показывает панель. */
  async function load(language: Language): Promise<void> {
    failure.value = null;
    if (loaded.value[language]) return;
    try {
      const { articles } = await sources[language]();
      loaded.value = { ...loaded.value, [language]: articles };
    } catch (error) {
      failure.value = errorText(error);
    }
  }

  /** Открывает справку на этой статье. История начинается заново: это новый вопрос. */
  function ask(article: ArticleId | null): void {
    open.value = true;
    history.value = [];
    place.value = { article, scroll: 0 };
  }

  /** Переходит внутри справки; `scroll` — где остановилось чтение нынешней статьи. */
  function go(article: ArticleId | null, scroll: number): void {
    if (article === place.value.article) return;
    history.value = [...history.value, { ...place.value, scroll }];
    place.value = { article, scroll: 0 };
  }

  /** Возвращается на прежнее место. */
  function back(): void {
    const last = history.value.at(-1);
    if (!last) return;
    history.value = history.value.slice(0, -1);
    place.value = last;
  }

  /** Закрывает справку. */
  function close(): void {
    open.value = false;
  }

  /** Открывает справку об этом, а если открыто именно это — закрывает. */
  function toggle(article: ArticleId): void {
    if (open.value && place.value.article === article) close();
    else ask(article);
  }

  return { open, place, history, loaded, failure, load, ask, go, back, close, toggle };
});
