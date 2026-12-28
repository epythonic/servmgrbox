//! Создание контейнера: проверка полей и команда запуска.

use super::actions::{check_image, check_name, invalid, Session};
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::containers::{ContainerDraft, ContainerOutcome, RestartPolicy};
use crate::ssh::{command_error, quote_shell, with_long_work_client};
use crate::storage::Store;
use crate::AppError;

/// Делит строку на слова по правилам кавычек POSIX. Подстановок (`$имя`,
/// обратных кавычек, масок) нет: такие знаки остаются как есть. `None` —
/// кавычка не закрыта или строка кончается обратной косой чертой.
fn split_words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        inner => word.push(inner),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        // В двойных кавычках черта экранирует только эти знаки.
                        '\\' if chars.peek().is_some_and(|next| "\"\\$`".contains(*next)) => {
                            word.extend(chars.next());
                        }
                        inner => word.push(inner),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            ch if ch.is_whitespace() => words.extend(word.take()),
            ch => word.get_or_insert_default().push(ch),
        }
    }
    words.extend(word);
    Some(words)
}

/// Порт контейнера: `80`, `8080:80`, `127.0.0.1:8080:80`, любой с `/udp`.
fn is_port(value: &str) -> bool {
    let (ports, protocol) = value.split_once('/').unwrap_or((value, "tcp"));
    if !matches!(protocol, "tcp" | "udp" | "sctp") {
        return false;
    }
    // Диапазон `8000-8010` пишется вместо каждого из портов.
    let number = |text: &str| {
        text.split('-').count() <= 2
            && text
                .split('-')
                .all(|part| part.parse::<u16>().is_ok_and(|port| port > 0))
    };
    let mut parts = ports.rsplitn(3, ':');
    let inside = parts.next().is_some_and(number);
    let outside = parts
        .next()
        .is_none_or(|port| port.is_empty() || number(port));
    let address = parts.next().is_none_or(|address| {
        let bare = address
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            .unwrap_or(address);
        bare.parse::<std::net::IpAddr>().is_ok()
    });
    inside && outside && address
}

/// Том: `откуда:куда` или `откуда:куда:параметры`; «куда» — полный путь.
fn is_volume(value: &str) -> bool {
    let parts = value.split(':').collect::<Vec<_>>();
    matches!(parts.as_slice(), [source, target] | [source, target, _]
        if !source.is_empty() && !source.starts_with('-') && target.starts_with('/'))
        && !value.chars().any(char::is_control)
}

/// Переменная окружения. Без знака равенства программа взяла бы значение из
/// окружения сервера.
fn is_variable(value: &str) -> bool {
    value.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with('-')
            && !name.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    }) && !value.contains('\0')
}

/// Объём памяти: число с приставкой `b`, `k`, `m` или `g`.
fn is_memory(value: &str) -> bool {
    value
        .strip_suffix(['b', 'k', 'm', 'g', 'B', 'K', 'M', 'G'])
        .unwrap_or(value)
        .parse::<u64>()
        .is_ok_and(|amount| amount > 0)
}

/// Собирает аргументы `run`. Недопустимое значение — отказ `InvalidInput`, в
/// котором оно названо. Всё, что ввёл пользователь, экранировано, а образ
/// стоит после `--`.
fn run_arguments(draft: &ContainerDraft) -> Result<String, AppError> {
    check_image(&draft.image)?;
    let mut arguments = String::from("run -d");
    let mut add = |flag: &str, value: &str| {
        arguments.push_str(&format!(" {flag} {}", quote_shell(value)));
    };
    if !draft.name.is_empty() {
        check_name(&draft.name)?;
        add("--name", &draft.name);
    }
    let policy = match draft.restart_policy {
        RestartPolicy::No => None,
        RestartPolicy::Always => Some("always"),
        RestartPolicy::UnlessStopped => Some("unless-stopped"),
        RestartPolicy::OnFailure => Some("on-failure"),
    };
    if let Some(policy) = policy {
        // Программа не совмещает перезапуск с удалением после завершения.
        if draft.remove_on_exit {
            return Err(invalid(policy));
        }
        add("--restart", policy);
    }
    if !draft.memory.is_empty() {
        if !is_memory(&draft.memory) {
            return Err(invalid(&draft.memory));
        }
        add("--memory", &draft.memory);
    }
    if !draft.cpus.is_empty() {
        if !draft
            .cpus
            .parse::<f64>()
            .is_ok_and(|cpus| cpus.is_finite() && cpus > 0.0)
        {
            return Err(invalid(&draft.cpus));
        }
        add("--cpus", &draft.cpus);
    }
    if !draft.network.is_empty() {
        check_name(&draft.network)?;
        add("--network", &draft.network);
    }
    type Check = fn(&str) -> bool;
    let lists: [(&str, &[String], Check); 3] = [
        ("-p", &draft.ports, is_port),
        ("-e", &draft.environment, is_variable),
        ("-v", &draft.volumes, is_volume),
    ];
    for (flag, values, check) in lists {
        for value in values {
            if !check(value) {
                return Err(invalid(value));
            }
            add(flag, value);
        }
    }
    let command = split_words(&draft.command).ok_or_else(|| invalid(&draft.command))?;
    if draft.remove_on_exit {
        arguments.push_str(" --rm");
    }
    arguments.push_str(&format!(" -- {}", quote_shell(&draft.image)));
    for word in command {
        arguments.push_str(&format!(" {}", quote_shell(&word)));
    }
    Ok(arguments)
}

/// Создаёт и запускает контейнер в фоне, одной командой и один раз. Образ,
/// которого на сервере нет, она скачивает сама, поэтому идёт по соединению для
/// долгой работы.
///
/// Возвращает состояние после запуска. Контейнер, который программа создала, но
/// не запустила (занят порт), лежит в отказе.
pub fn create_container(
    store: &Store,
    server_id: &str,
    draft: &ContainerDraft,
    operation_id: Option<&str>,
) -> Result<ContainerOutcome, AppError> {
    let arguments = run_arguments(draft)?;
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let mut session = Session::open(client, profile, store)?;
        if !draft.name.is_empty() && session.container(&draft.name)?.is_some() {
            return Err(ContainerFailure::new(ContainerReason::NameTaken, &draft.name).into());
        }
        let output = session.run(&arguments)?;
        // Идентификатор печатается последней строкой, в том числе когда
        // контейнер создан, но не запустился.
        let id = output
            .stdout
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .filter(|line| check_name(line).is_ok())
            .map(str::to_string);
        if output.exit_code == 0 {
            return Ok(match id {
                Some(id) => session.settled(&id),
                None => ContainerOutcome::Unknown {
                    detail: String::new(),
                },
            });
        }
        let left = id.and_then(|id| session.container(&id).ok().flatten());
        Err(ContainerFailure {
            detail: command_error(&output),
            container: left.map(Box::new),
            ..ContainerFailure::new(ContainerReason::Failed, &draft.image)
        }
        .into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_error::Refusal;

    /// Слова команды делятся как в оболочке, но без подстановок.
    #[test]
    fn a_command_is_split_like_in_a_shell() {
        for (text, words) in [
            ("", vec![]),
            ("  --port  80 ", vec!["--port", "80"]),
            (
                "sh -c 'echo \"a  b\"; id'",
                vec!["sh", "-c", "echo \"a  b\"; id"],
            ),
            (
                r#"a\ b "c\"d" "e\n" '' $HOME"#,
                vec!["a b", "c\"d", "e\\n", "", "$HOME"],
            ),
            ("x'y'\"z\"", vec!["xyz"]),
        ] {
            assert_eq!(split_words(text).unwrap(), words, "{text}");
        }
        for text in ["'a", "\"a", "a\\"] {
            assert_eq!(split_words(text), None, "{text}");
        }
    }

    /// Порты, тома, переменные и объёмы проверяются до сервера.
    #[test]
    fn values_are_checked_before_the_server() {
        for port in [
            "80",
            "8080:80",
            "127.0.0.1:8080:80",
            "127.0.0.1::80",
            "[::1]:8080:80/udp",
            "8000-8010:8000-8010",
        ] {
            assert!(is_port(port), "{port}");
        }
        for port in [
            "", "0:80", "80:web", "70000:80", "80/icmp", "host:1:2", "-p", "1-2-3:4",
        ] {
            assert!(!is_port(port), "{port}");
        }
        for volume in ["data:/data", "/srv:/srv:ro"] {
            assert!(is_volume(volume), "{volume}");
        }
        for volume in ["data", "data:rel", ":/data", "a:/b:c:d", "-v:/x"] {
            assert!(!is_volume(volume), "{volume}");
        }
        assert!(is_variable("A=") && is_variable("A=b=c d"));
        assert!(!is_variable("A") && !is_variable("=a") && !is_variable("A B=c"));
        assert!(is_memory("512m") && is_memory("1024") && !is_memory("1.5g") && !is_memory("m"));
    }

    /// Каждое значение экранировано, образ стоит после `--`, а команда уходит
    /// без добавленной оболочки.
    #[test]
    fn the_command_is_built_from_the_fields() {
        let draft = ContainerDraft {
            image: "nginx:1".to_string(),
            name: "web".to_string(),
            command: "--port '80 81'".to_string(),
            ports: vec!["8080:80".to_string()],
            environment: vec!["KEY=it's".to_string()],
            volumes: vec!["data:/data".to_string()],
            network: "shop".to_string(),
            restart_policy: RestartPolicy::UnlessStopped,
            memory: "64m".to_string(),
            cpus: "0.5".to_string(),
            ..ContainerDraft::default()
        };
        let expected = [
            "run -d --name",
            "web",
            "--restart",
            "unless-stopped",
            "--memory",
            "64m",
            "--cpus",
            "0.5",
            "--network",
            "shop",
            "-p",
            "8080:80",
            "-e",
            "KEY=it's",
            "-v",
            "data:/data",
            "--",
            "nginx:1",
            "--port",
            "80 81",
        ];
        let flags = [
            "run -d --name",
            "--restart",
            "--memory",
            "--cpus",
            "--network",
            "-p",
            "-e",
            "-v",
            "--",
        ];
        let expected = expected
            .iter()
            .enumerate()
            .map(|(index, word)| {
                if flags.contains(word) && index < 18 {
                    word.to_string()
                } else {
                    quote_shell(word)
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(run_arguments(&draft).unwrap(), expected);
        let once = ContainerDraft {
            image: "job".to_string(),
            remove_on_exit: true,
            ..ContainerDraft::default()
        };
        assert_eq!(
            run_arguments(&once).unwrap(),
            format!("run -d --rm -- {}", quote_shell("job"))
        );
    }

    /// Недопустимое значение названо, а несовместимые параметры отклонены.
    #[test]
    fn a_wrong_value_is_named() {
        let draft = |change: fn(&mut ContainerDraft)| {
            let mut draft = ContainerDraft {
                image: "app".to_string(),
                ..ContainerDraft::default()
            };
            change(&mut draft);
            ContainerFailure::of(&run_arguments(&draft).unwrap_err())
                .cloned()
                .unwrap()
        };
        for (failure, target) in [
            (
                draft(|it| it.image = "--privileged".to_string()),
                "--privileged",
            ),
            (draft(|it| it.image = String::new()), ""),
            (draft(|it| it.name = "a b".to_string()), "a b"),
            (draft(|it| it.ports = vec!["80:x".to_string()]), "80:x"),
            (draft(|it| it.command = "echo 'a".to_string()), "echo 'a"),
            (draft(|it| it.cpus = "NaN".to_string()), "NaN"),
            (
                draft(|it| {
                    it.remove_on_exit = true;
                    it.restart_policy = RestartPolicy::Always;
                }),
                "always",
            ),
        ] {
            assert_eq!(
                (failure.reason, failure.target.as_str()),
                (ContainerReason::InvalidInput, target)
            );
        }
    }
}
