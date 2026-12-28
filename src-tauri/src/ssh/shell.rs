//! Слова для оболочки сервера: кавычки, запуск скрипта из ввода и имена, которые
//! можно подставлять в команду.

use crate::AppError;

/// Оболочка, которая читает скрипт из стандартного ввода. Язык сообщений
/// постоянный, а задаёт его `env`: оболочка входа бывает и `csh`, а она запись
/// `ИМЯ=значение команда` не понимает.
pub(crate) const POSIX_SHELL: &str = "env LC_ALL=C sh -s";

/// Значение в одинарных кавычках: оболочка не увидит в нём ничего, кроме текста.
pub(crate) fn quote_shell(value: &str) -> String {
    ["'", &value.replace('\'', r"'\''"), "'"].concat()
}

/// Аргументы для оболочки одной строкой: каждый в кавычках.
pub(crate) fn quote_all(arguments: &[&str]) -> String {
    let quoted: Vec<String> = arguments.iter().map(|text| quote_shell(text)).collect();
    quoted.join(" ")
}

/// Команда, которая выполнит скрипт из ввода и передаст ему аргументы.
pub(crate) fn script_command(arguments: &[&str]) -> String {
    if arguments.is_empty() {
        return POSIX_SHELL.to_string();
    }
    format!("{POSIX_SHELL} -- {}", quote_all(arguments))
}

/// Проверяет имя юнита systemd до того, как оно попадёт в команду. Знаки —
/// только те, из которых systemd сам составляет имена; дефис в начале
/// запрещён, потому что systemctl и journalctl прочли бы такое имя как свой
/// параметр.
pub(crate) fn validate_unit_name(value: &str) -> Result<(), AppError> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric() || matches!(character, ':' | '_' | '.' | '@' | '\\' | '-')
    };
    let sound =
        (1..=255).contains(&value.len()) && !value.starts_with('-') && value.chars().all(allowed);
    if sound {
        Ok(())
    } else {
        Err("Invalid systemd service name".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Настоящая оболочка получает из кавычек ровно то, что в них положили.
    #[cfg(unix)]
    #[test]
    fn a_real_shell_reads_back_what_was_quoted() {
        let values = [
            "",
            "plain",
            "it's",
            "''",
            "'; rm -rf /; '",
            "$(id) `id` $HOME \\ \" * ?",
            "две\nстроки",
            "-n",
        ];
        let command = format!("printf '[%s]' {}", quote_all(&values));
        let output = std::process::Command::new("sh")
            .args(["-c", &command])
            .output()
            .unwrap();
        let expected: String = values.iter().map(|value| format!("[{value}]")).collect();
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    }

    /// Аргумент, похожий на параметр, достаётся скрипту, а не оболочке.
    #[test]
    fn arguments_stand_after_the_end_of_options() {
        assert_eq!(script_command(&[]), "env LC_ALL=C sh -s");
        assert_eq!(
            script_command(&["-x", "it's"]),
            r"env LC_ALL=C sh -s -- '-x' 'it'\''s'"
        );
    }

    /// Имя службы не может нести с собой вторую команду.
    #[test]
    fn unit_names_cannot_carry_a_command() {
        for name in [
            "ssh.service",
            "getty@tty1.service",
            r"dev-disk-by\x2did.swap",
        ] {
            assert!(validate_unit_name(name).is_ok(), "{name}");
        }
        let long = format!("{}.service", "a".repeat(250));
        for name in [
            "",
            " ",
            "a b",
            "a;b",
            "a&b",
            "a|b",
            "a\nb",
            "-p.service",
            "--now",
            "a$(id).service",
            "a'b.service",
            "a/b.service",
            "служба.service",
            long.as_str(),
        ] {
            assert!(validate_unit_name(name).is_err(), "{name:?}");
        }
    }
}
