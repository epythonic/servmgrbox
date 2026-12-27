/**
 * Форма статьи справки и разбор её текста.
 *
 * В тексте есть три вида вставок: `{@firewall}` — ссылка на статью с её названием
 * из словаря, `{=firewall.enable}` — надпись интерфейса по ключу словаря и
 * обратные кавычки вокруг имён файлов и команд. Имена разделов и кнопок так не
 * расходятся с интерфейсом. Разметка из текста не собирается: части рисует
 * компонент.
 */
import { isSectionId, type SectionId } from "@/shared/sections";

/** Статьи не о разделах, в порядке оглавления. */
export const generalIds = ["start", "connection", "vault", "root", "inventory", "problems", "operations", "shortcuts", "app-data"] as const;

/** Имя статьи не о разделе. */
export type GeneralId = (typeof generalIds)[number];

/** Имя статьи: у каждого раздела она своя. */
export type ArticleId = GeneralId | SectionId;

/** Кусок статьи. */
export type Block =
  | { kind: "heading" | "text" | "warning"; text: string }
  /** `steps` — действия по порядку, `list` — перечисление. */
  | { kind: "list" | "steps"; items: readonly string[] };

/** Хотя бы один кусок: пустую часть статьи проверка типов не пропустит. */
export type Blocks = readonly [Block, ...Block[]];

/** На какие вопросы отвечает статья о разделе, по порядку. Заголовки частей лежат в словаре. */
export const partIds = ["shows", "changes", "root", "risks", "undo"] as const;

/** Часть статьи о разделе. */
export type PartId = (typeof partIds)[number];

/** Статья о разделе: что показано, что меняется на сервере, когда нужен root, что может пойти не так, как отменить. */
export type SectionArticle = Readonly<Record<PartId, Blocks>>;

/** Все статьи одного языка. Без статьи о каком-нибудь разделе приложение не собрать. */
export type Articles = Readonly<Record<GeneralId, Blocks> & Record<SectionId, SectionArticle>>;

/** Подзаголовок. */
export const heading = (text: string): Block => ({ kind: "heading", text });
/** Абзац. */
export const text = (value: string): Block => ({ kind: "text", text: value });
/** Предупреждение: можно потерять доступ или данные. */
export const warning = (value: string): Block => ({ kind: "warning", text: value });
/** Перечисление. */
export const list = (...items: string[]): Block => ({ kind: "list", items });
/** Действия по порядку. */
export const steps = (...items: string[]): Block => ({ kind: "steps", items });

/** Есть ли статья с таким именем. */
export function isArticleId(value: string): value is ArticleId {
  return isSectionId(value) || generalIds.some((id) => id === value);
}

/** Есть ли у статьи части: такова каждая статья о разделе. */
export function isGeneralId(id: ArticleId): id is GeneralId {
  return generalIds.some((general) => general === id);
}

/** Часть строки: обычный текст, имя файла или команды, ссылка на статью, надпись интерфейса. */
export type Piece =
  | { kind: "plain"; text: string }
  | { kind: "code"; text: string }
  | { kind: "article"; id: ArticleId }
  | { kind: "label"; key: string };

const insertion = /`([^`]+)`|\{@([\w-]+)\}|\{=([\w.-]+)\}/g;

/** Делит строку статьи на части. Непонятная вставка остаётся текстом: её находит тест, а не читатель. */
export function piecesOf(line: string): Piece[] {
  const pieces: Piece[] = [];
  let from = 0;
  for (const match of line.matchAll(insertion)) {
    const [whole, code, id, key] = match;
    if (id !== undefined && !isArticleId(id)) continue;
    if (match.index > from) pieces.push({ kind: "plain", text: line.slice(from, match.index) });
    from = match.index + whole.length;
    if (code !== undefined) pieces.push({ kind: "code", text: code });
    else if (id !== undefined) pieces.push({ kind: "article", id });
    else if (key !== undefined) pieces.push({ kind: "label", key });
  }
  if (from < line.length) pieces.push({ kind: "plain", text: line.slice(from) });
  return pieces;
}

/** Строки куска статьи. */
export function linesOf(block: Block): readonly string[] {
  return "items" in block ? block.items : [block.text];
}

/** Все куски статьи подряд. */
export function blocksOf(articles: Articles, id: ArticleId): Block[] {
  if (isGeneralId(id)) return [...articles[id]];
  const article = articles[id];
  return partIds.flatMap((part) => [...article[part]]);
}
