//! Постраничный вывод длинных списков.

use crate::models::Page;

/// Больше строк за один запрос не отдаётся.
const MAX_PAGE_SIZE: usize = 5_000;

/// Размер страницы в допустимых границах.
pub(crate) fn page_limit(limit: usize) -> usize {
    limit.clamp(1, MAX_PAGE_SIZE)
}

/// Собирает страницу. Вызывающий читает на одну запись больше `limit`: лишняя
/// показывает, что есть продолжение, и отбрасывается.
pub(crate) fn page<T>(mut items: Vec<T>, limit: usize) -> Page<T> {
    let has_more = items.len() > limit;
    items.truncate(limit);
    Page { items, has_more }
}
