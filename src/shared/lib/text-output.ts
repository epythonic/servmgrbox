/**
 * Вывод программы как текст: без управляющих последовательностей терминала и с
 * тем, что осталось бы на экране после возврата каретки. Выводу, который
 * приходит порциями, нужен `LiveText`: последовательность бывает разрезана.
 */

/**
 * Последовательности терминала: цвета и движение курсора (CSI), заголовок окна
 * (OSC) и короткие команды. Незаконченная в конце текста тоже убирается.
 */
// eslint-disable-next-line no-control-regex -- убираются именно управляющие знаки
const sequences = /\u001b(?:\[[0-?]*[ -/]*[@-~]?|[\]P^_X][^\u0007\u001b]*(?:\u0007|\u001b\\)?|[ -/]*[0-~]?)/gu;
/** Остальные управляющие знаки, кроме табуляции, конца строки, возврата каретки и забоя. */
// eslint-disable-next-line no-control-regex -- убираются именно управляющие знаки
const controls = /[\u0000-\u0007\u000b\u000c\u000e-\u001f\u007f]/gu;

/** Строка, какой её оставил бы терминал: возврат каретки пишет поверх прежнего, забой стирает знак. */
function settled(line: string): string {
  let shown = line;
  if (shown.includes("\r")) {
    shown = shown.split("\r").reduce((previous, next) => next + previous.slice(next.length));
  }
  if (!shown.includes("\b")) return shown;
  const kept: string[] = [];
  for (const sign of shown) {
    if (sign === "\b") kept.pop();
    else kept.push(sign);
  }
  return kept.join("");
}

/** Превращает вывод программы в обычный текст. */
export function plainText(raw: string): string {
  const text = raw.replace(sequences, "").replace(controls, "");
  if (!/[\r\b]/u.test(text)) return text;
  return text.replaceAll("\r\n", "\n").split("\n").map(settled).join("\n");
}

/** Текст, который собирается из порций вывода. Объект каждый раз новый. */
export interface LiveText {
  /** Законченные строки, уже без последовательностей. */
  lines: string;
  /** Последняя строка как пришла: её продолжение может изменить показанное. */
  rest: string;
  /** Показано не всё: начало отброшено. */
  cut: boolean;
}

/** Вывода ещё не было. */
export const noText: LiveText = { lines: "", rest: "", cut: false };

/** Сколько знаков вывода показывать, пока программа работает: целиком он придёт в конце. */
export const liveLimit = 100_000;

/** Дописывает порцию; `skipped` — перед ней пропущена часть вывода. */
export function addText(text: LiveText, chunk: string, skipped: boolean): LiveText {
  // Прежнее без пропущенной части с новым не соединить.
  const before = skipped ? noText : text;
  const raw = before.rest + chunk;
  const end = raw.lastIndexOf("\n") + 1;
  let lines = before.lines + plainText(raw.slice(0, end));
  let rest = raw.slice(end);
  let cut = text.cut || skipped;
  if (rest.length > liveLimit) {
    rest = rest.slice(-liveLimit);
    cut = true;
  }
  if (lines.length > liveLimit) {
    const from = lines.length - liveLimit;
    lines = lines.slice(lines.indexOf("\n", from) + 1 || from);
    cut = true;
  }
  return { lines, rest, cut };
}

/** Собранный текст для показа. */
export function shownText({ lines, rest }: LiveText): string {
  return lines + plainText(rest);
}
