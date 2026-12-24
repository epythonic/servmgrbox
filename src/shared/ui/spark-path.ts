/** Путь линии графика из ряда значений. Отдельно от компонента, чтобы проверять без страницы. */

/** Размеры графика и его шкала. */
export interface SparkFrame {
  width: number;
  height: number;
  /** Значение у верхнего края; нижний край — ноль. */
  max: number;
  /** На сколько значений рассчитана ширина. Ряд короче занимает правую часть. */
  slots: number;
  /** Отступ сверху и снизу, чтобы линия у края не обрезалась. */
  inset?: number;
}

/**
 * Строит атрибут `d` для SVG. Последнее значение стоит у правого края, шаг
 * между соседними значениями постоянный. `null` рвёт линию: через
 * неизмеренное место она не проводится. Значение без соседей рисуется
 * точкой (отрезком нулевой длины, которому круглый конец линии даёт форму).
 */
export function sparkPath(values: readonly (number | null)[], frame: SparkFrame): string {
  const { width, height, slots } = frame;
  const inset = frame.inset ?? 1;
  const max = frame.max > 0 ? frame.max : 1;
  const step = slots > 1 ? width / (slots - 1) : 0;
  const shown = values.slice(-slots);
  /** Округляет координату до сотых: точнее экран не покажет, а атрибут короче. */
  const round = (value: number): number => Math.round(value * 100) / 100;
  const commands: string[] = [];
  let drawing = false;
  shown.forEach((value, index) => {
    if (value === null || !Number.isFinite(value)) {
      drawing = false;
      return;
    }
    const x = round(width - (shown.length - 1 - index) * step);
    const share = Math.min(1, Math.max(0, value / max));
    const y = round(height - inset - share * (height - 2 * inset));
    const next = shown[index + 1];
    const alone = !drawing && (next === undefined || next === null || !Number.isFinite(next));
    commands.push(drawing ? `L${x} ${y}` : alone ? `M${x} ${y}h0` : `M${x} ${y}`);
    drawing = true;
  });
  return commands.join("");
}

/** Сколько в ряду измеренных значений: график показывают, когда их хотя бы два. */
export function measuredCount(values: readonly (number | null)[]): number {
  return values.filter((value) => value !== null && Number.isFinite(value)).length;
}
