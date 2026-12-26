/** Правила нового мастер-пароля. Бэкенд проверяет длину ещё раз. */

/** Сколько знаков в мастер-пароле не меньше; то же число в `credentials.rs`. */
const shortest = 8;

/** Чем плох новый мастер-пароль; `null`, если он годится. */
export function newPasswordProblem(password: string, repeated: string): "tooShort" | "mismatch" | null {
  // Знаки, а не единицы UTF-16: так же считает бэкенд.
  if ([...password].length < shortest) return "tooShort";
  return password === repeated ? null : "mismatch";
}
