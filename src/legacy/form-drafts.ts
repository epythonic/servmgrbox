/**
 * Черновики форм старых экранов. Старый экран перерисовывается целиком, а
 * перерисовать его может и то, к чему пользователь отношения не имеет: фоновая
 * загрузка закончилась, таймер перечитал список. Набранное в форме живёт только
 * в разметке и при этом пропадало бы. Здесь оно снимается перед перерисовкой
 * и возвращается после, если форма осталась той же.
 *
 * «Той же» значит: то же имя (`data-form`) и те же исходные значения полей.
 * Форма, открытая для другой записи или заново заполненная экраном, получает
 * другие исходные значения, и чужой черновик в неё не попадает.
 */

/** Поле, в которое можно что-то ввести. */
type Field = HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement;

/** Набранное в одном поле. Поля с одним именем различаются порядковым номером. */
interface FieldDraft {
  name: string;
  index: number;
  value: string;
  checked: boolean;
}

/** Набранное в одной форме. */
export interface FormDraft {
  /** Имя формы из `data-form`. */
  form: string;
  /** Исходные значения полей на момент снимка: по ним узнаётся та же форма. */
  defaults: string;
  fields: FieldDraft[];
}

/** Где стоял курсор перед перерисовкой. */
export interface FocusDraft {
  form: string;
  name: string;
  index: number;
  /** Выделение; `null` у полей, где его нет (флажок, список). */
  start: number | null;
  end: number | null;
  scroll: number;
}

/** Именованные поля формы в порядке разметки. */
function fieldsOf(form: HTMLFormElement): Field[] {
  return [...form.querySelectorAll<Field>("input[name], textarea[name], select[name]")];
}

/** Порядковый номер поля среди полей формы с тем же именем. */
function indexOf(fields: readonly Field[], field: Field): number {
  return fields.filter((other) => other.name === field.name).indexOf(field);
}

/** Поле ставит отметку, а не хранит текст. */
function isToggle(field: Field): field is HTMLInputElement {
  return field instanceof HTMLInputElement && (field.type === "checkbox" || field.type === "radio");
}

/** Значение, с которым экран нарисовал поле. */
function defaultOf(field: Field): string {
  if (field instanceof HTMLSelectElement) return [...field.options].filter((option) => option.defaultSelected).map((option) => option.value).join("\n");
  if (isToggle(field)) return `${field.value}:${field.defaultChecked ? "on" : "off"}`;
  return field.defaultValue;
}

/** Исходные значения всех полей формы одной строкой. */
function defaultsOf(form: HTMLFormElement): string {
  return fieldsOf(form).map((field) => `${field.name}\u0000${defaultOf(field)}`).join("\u0001");
}

/** Формы экрана с именем. */
function formsOf(root: ParentNode): HTMLFormElement[] {
  return [...root.querySelectorAll<HTMLFormElement>("form[data-form]")];
}

/** Снимает набранное в формах, которые пользователь менял. Вызывается перед перерисовкой. */
export function captureDrafts(root: ParentNode, changed: ReadonlySet<string>): FormDraft[] {
  return formsOf(root)
    .filter((form) => changed.has(form.dataset.form ?? ""))
    .map((form) => {
      const fields = fieldsOf(form);
      return {
        form: form.dataset.form ?? "",
        defaults: defaultsOf(form),
        fields: fields.map((field) => ({ name: field.name, index: indexOf(fields, field), value: field.value, checked: isToggle(field) && field.checked })),
      };
    });
}

/**
 * Возвращает набранное в формы, которые остались теми же. Вызывается после
 * перерисовки, до того как экран достроит свои списки выбора. Отвечает именами
 * форм, получивших черновик.
 */
export function applyDrafts(root: ParentNode, drafts: readonly FormDraft[]): Set<string> {
  const applied = new Set<string>();
  for (const form of formsOf(root)) {
    const draft = drafts.find((item) => item.form === form.dataset.form && item.defaults === defaultsOf(form));
    if (!draft) continue;
    const fields = fieldsOf(form);
    for (const field of fields) {
      const saved = draft.fields.find((item) => item.name === field.name && item.index === indexOf(fields, field));
      if (!saved) continue;
      if (isToggle(field)) field.checked = saved.checked;
      else field.value = saved.value;
    }
    applied.add(draft.form);
  }
  return applied;
}

/** Запоминает поле формы, в котором стоит курсор. */
export function captureFocus(root: ParentNode): FocusDraft | null {
  const field = document.activeElement;
  if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement || field instanceof HTMLSelectElement) || !field.name) return null;
  const form = field.closest<HTMLFormElement>("form[data-form]");
  if (!form || !root.contains(form)) return null;
  // У полей без текста (флажок, число) обращение к выделению бросает исключение или отвечает `null`.
  const selectable = field instanceof HTMLTextAreaElement || (field instanceof HTMLInputElement && ["text", "search", "url", "tel", "password"].includes(field.type));
  return {
    form: form.dataset.form ?? "",
    name: field.name,
    index: indexOf(fieldsOf(form), field),
    start: selectable ? field.selectionStart : null,
    end: selectable ? field.selectionEnd : null,
    scroll: field.scrollTop,
  };
}

/** Возвращает курсор в то же поле той же формы, если она осталась на экране. */
export function restoreFocus(root: ParentNode, focus: FocusDraft | null): void {
  if (!focus) return;
  const form = formsOf(root).find((item) => item.dataset.form === focus.form);
  if (!form) return;
  const fields = fieldsOf(form);
  const field = fields.find((item) => item.name === focus.name && indexOf(fields, item) === focus.index);
  if (!field) return;
  field.focus({ preventScroll: true });
  if (focus.start !== null && focus.end !== null && !(field instanceof HTMLSelectElement)) field.setSelectionRange(Math.min(focus.start, field.value.length), Math.min(focus.end, field.value.length));
  field.scrollTop = focus.scroll;
}
