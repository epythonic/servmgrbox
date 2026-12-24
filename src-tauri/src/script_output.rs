//! Вывод серверных скриптов, разделённый на части строками с меткой.
//!
//! Метку для каждого запуска придумывает приложение, а скрипт печатает её
//! перед каждой частью, поэтому текст сервера (описание службы, имя
//! контейнера, строка журнала) не может подделать начало части.

use std::collections::HashMap;

/// Слово для строк, делящих вывод скрипта на части: буквы и цифры.
pub(crate) fn new_mark() -> String {
    format!("m{}", uuid::Uuid::new_v4().simple())
}

/// Делит вывод скрипта на части по строкам «метка, пробел, имя части».
pub(crate) fn sections<'a>(output: &'a str, mark: &str) -> HashMap<&'a str, Vec<&'a str>> {
    let mut parts: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut current = None;
    for line in output.lines() {
        match line
            .strip_prefix(mark)
            .and_then(|rest| rest.strip_prefix(' '))
        {
            Some(name) => {
                parts.entry(name).or_default();
                current = Some(name);
            }
            None => {
                if let Some(lines) = current.and_then(|name| parts.get_mut(name)) {
                    lines.push(line);
                }
            }
        }
    }
    parts
}
