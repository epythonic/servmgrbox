//! Вывод серверных скриптов, разделённый на части строками с меткой.
//!
//! Метку для каждого запуска придумывает приложение, а скрипт печатает её
//! перед каждой частью, поэтому текст сервера (описание службы, имя
//! контейнера, строка журнала) не может подделать начало части.

use crate::ssh::quote_shell;
use std::collections::HashMap;

/// Слово для строк, делящих вывод скрипта на части: буквы и цифры.
pub(crate) fn new_mark() -> String {
    format!("m{}", uuid::Uuid::new_v4().simple())
}

/// Команда для сервера и начало её ввода: метка, скрипт и `work` — текст, с которым
/// он работает. Скрипт видит их в переменных `mark` и `work`, а ввод после них
/// остаётся открытым и достаётся ему.
///
/// Всё идёт через ввод, а не в самой команде: оболочка входа бывает csh, а она
/// не понимает перевод строки в кавычках, и метку из аргументов напечатал бы
/// `ps`. `dd` забирает ввод побайтно: оболочка прочла бы его блоками и съела бы
/// следующие слова приложения. Метка в конце текста подтверждает, что он дошёл
/// целиком: начало оборванной команды могло бы удалить не то.
pub(crate) fn over_stdin(script: &str, work: &str, mark: &str) -> (String, Vec<u8>) {
    let loader = format!(
        "take() {{ dd bs=1 count=$1 2>/dev/null; }}; mark=$(take {}); script=$(take {}); work=$(take {}); case $work in *\"$mark\") work=${{work%\"$mark\"}}; eval \"$script\";; esac",
        mark.len(),
        script.len(),
        work.len() + mark.len()
    );
    (
        format!("sh -c {}", quote_shell(&loader)),
        [mark, script, work, mark].concat().into_bytes(),
    )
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
