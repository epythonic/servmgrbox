/**
 * Полученные строки журнала: сборка из порций, предел и отметки о пропусках.
 * Ничего не теряется молча: на месте отброшенного стоит отметка с числом строк.
 */
import { plainText } from "@/shared/lib/text-output";

/**
 * Строка на экране: текст журнала или отметка.
 *
 * - `dropped` — здесь отброшено `count` строк, их было больше предела;
 * - `resumed` — слежение прерывалось, строки могли пропасть.
 *
 * Номера идут подряд, по ним экран находит прежнее место.
 */
export type LogRow =
  | { kind: "line"; id: number; text: string }
  | { kind: "dropped"; id: number; count: number }
  | { kind: "resumed"; id: number };

/** Сколько знаков журнала хранить на вкладку. */
export const textLimit = 2 * 1024 * 1024;

/** Накопитель строк одной вкладки. */
export class LogLines {
  readonly #limit: number;
  #rows: LogRow[] = [];
  /** Последняя строка без перевода: её продолжение придёт со следующей порцией. */
  #rest = "";
  #size = 0;
  #nextId = 0;
  /** Сколько строк журнала получено за всё время. */
  #received = 0;

  constructor(limit = textLimit) {
    this.#limit = limit;
  }

  /** Сколько строк журнала получено за всё время, вместе с отброшенными отсюда. */
  get received(): number {
    return this.#received;
  }

  /** Всё, что хранится. Массив каждый раз новый. */
  rows(): readonly LogRow[] {
    return this.#rest ? [...this.#rows, { kind: "line", id: this.#nextId, text: plainText(this.#rest) }] : [...this.#rows];
  }

  /** Дописывает порцию; `dropped` — сколько строк перед ней отбросил бэкенд. */
  append(text: string, dropped = 0): void {
    if (dropped > 0) {
      this.#endLine();
      this.#push({ kind: "dropped", id: this.#nextId, count: dropped });
    }
    const pieces = (this.#rest + text).split("\n");
    this.#rest = (pieces.pop() ?? "").slice(-this.#limit);
    for (const piece of pieces) this.#line(piece);
    this.#cut();
  }

  /** Отмечает, что дальше идёт новое слежение: между ним и прежним строки могли пропасть. */
  resume(): void {
    this.#endLine();
    if (this.#rows.length) this.#push({ kind: "resumed", id: this.#nextId });
  }

  /** Убирает всё с экрана. Журнал на сервере остаётся. */
  clear(): void {
    this.#rows = [];
    this.#rest = "";
    this.#size = 0;
  }

  /** Заканчивает недописанную строку. */
  #endLine(): void {
    if (this.#rest) this.#line(this.#rest);
    this.#rest = "";
  }

  /** Добавляет законченную строку журнала. */
  #line(raw: string): void {
    const text = plainText(raw.endsWith("\r") ? raw.slice(0, -1) : raw);
    this.#received += 1;
    this.#size += text.length + 1;
    this.#push({ kind: "line", id: this.#nextId, text });
  }

  /** Добавляет строку или отметку под следующим номером. */
  #push(row: LogRow): void {
    this.#rows.push(row);
    this.#nextId += 1;
  }

  /** Оставляет последние строки в пределах `limit` и отметку вместо остальных. */
  #cut(): void {
    if (this.#size <= this.#limit) return;
    let count = 0;
    let index = 0;
    while (index < this.#rows.length - 1 && this.#size > this.#limit) {
      const row = this.#rows[index];
      if (row?.kind === "line") {
        this.#size -= row.text.length + 1;
        count += 1;
      } else if (row?.kind === "dropped") count += row.count;
      index += 1;
    }
    const first = this.#rows[index - 1];
    if (first) this.#rows.splice(0, index, { kind: "dropped", id: first.id, count });
  }
}

/** Строки журнала, в которых есть искомое, без учёта регистра; отметки в поиск не входят. */
export function matching(rows: readonly LogRow[], query: string): readonly LogRow[] {
  const wanted = query.trim().toLowerCase();
  return wanted ? rows.filter((row) => row.kind === "line" && row.text.toLowerCase().includes(wanted)) : rows;
}

/** Текст строк для буфера обмена; отметки в него не попадают. */
export function textOf(rows: readonly LogRow[]): string {
  return rows.flatMap((row) => (row.kind === "line" ? [row.text] : [])).join("\n");
}
