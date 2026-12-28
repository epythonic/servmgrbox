//! Чтение контейнеров, образов, томов и сетей скриптом `container_items.sh` и
//! разбор состояния контейнера. Этим пользуются «Контейнеры», Compose и опись сервера.

use crate::container_runtime;
use crate::models::ServerProfile;
use crate::script_output::{new_mark, sections};
use crate::ssh::Limits;
use crate::ssh::{ContainerRuntime, SshClient};
use crate::storage::Store;
use crate::AppError;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

/// Состояние контейнера. Слова Docker и Podman, которые значат одно и то же,
/// сведены вместе.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerState {
    Running,
    /// Падает и запускается снова по политике перезапуска.
    Restarting,
    Paused,
    Exited,
    /// Создан, но ни разу не запускался.
    Created,
    /// Останавливается или удаляется.
    Removing,
    Dead,
    /// Слово, которого приложение не знает; оно лежит рядом.
    Other,
}

/// Итог проверки здоровья. У контейнера без проверки его нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerHealth {
    Healthy,
    Unhealthy,
    /// Проверка ещё не дала ответа.
    Starting,
}

/// Контейнер в списке. Чего программа не сообщила, того нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    /// Полный идентификатор.
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: ContainerState,
    /// Слово программы, если приложение его не знает.
    pub state_raw: Option<String>,
    pub health: Option<ContainerHealth>,
    /// Когда запущен в последний раз, секунды Unix.
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    /// Сколько секунд работает, по часам сервера; у неработающего этого нет.
    pub running_seconds: Option<i64>,
    /// Код последнего завершения; у работающего его нет.
    pub exit_code: Option<i32>,
    /// Завершился с ошибкой, и системе при этом не хватило отведённой ему памяти.
    pub out_of_memory: bool,
    /// Порты в записи программы: `0.0.0.0:8080->80/tcp`.
    pub ports: Vec<String>,
    pub restart_policy: Option<String>,
    /// Создан с `--rm`: остановка удалит его вместе с безымянными томами.
    pub auto_remove: bool,
    /// Проект Compose, который создал контейнер.
    pub project: Option<String>,
}

/// Скрипт, который читает список одного вида ресурсов.
const ITEMS_SCRIPT: &str = include_str!("scripts/container_items.sh");
/// Предел вывода скрипта. Состояние одного контейнера занимает до 20 КБ: в нём
/// лежит журнал проверок здоровья.
const ITEMS_LIMIT_BYTES: usize = 16 * 1024 * 1024;
/// Сколько байт из этого предела отдано состояниям; остальное — записям списка.
/// Что не поместилось, скрипт не печатает и говорит об этом.
const STATES_LIMIT_BYTES: usize = 13 * 1024 * 1024;
/// Сколько записей уходит в интерфейс; сверх этого список помечен неполным.
pub(crate) const ITEM_LIMIT: usize = 2000;

/// Целый ответ [`ITEMS_SCRIPT`] вместе со своей меткой.
pub(crate) struct Answer {
    output: String,
    mark: String,
}

impl Answer {
    /// Спрашивает об одном разделе; `run` запускает скрипт с этими аргументами.
    /// Оборванный ответ — ошибка: по нему список приняли бы за полный.
    fn ask(
        runtime: &ContainerRuntime,
        section: &str,
        only: &str,
        run: impl FnOnce(&[&str]) -> Result<String, AppError>,
    ) -> Result<Self, AppError> {
        let mark = new_mark();
        let limit = (ITEM_LIMIT + 1).to_string();
        let room = STATES_LIMIT_BYTES.to_string();
        let output = run(&[&runtime.program, &mark, section, &limit, &room, only])?;
        let answer = Self { output, mark };
        if !answer.parts().contains_key("end") {
            return Err("The container runtime returned an incomplete resource response".into());
        }
        Ok(answer)
    }

    /// Строки ответа по частям.
    pub(crate) fn parts(&self) -> HashMap<&str, Vec<&str>> {
        sections(&self.output, &self.mark)
    }
}

/// Читает записи одного раздела с правами среды. `only` оставляет один
/// контейнер: по имени или полному идентификатору.
pub(crate) fn read_items(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    section: &str,
    only: &str,
) -> Result<Answer, AppError> {
    Answer::ask(runtime, section, only, |arguments| {
        container_runtime::run_script(
            client,
            profile,
            store,
            runtime,
            ITEMS_SCRIPT,
            arguments,
            Limits::of_output(ITEMS_LIMIT_BYTES),
        )
    })
}

/// Читает записи одного раздела от пользователя соединения.
fn read_without_root(
    client: &mut SshClient,
    runtime: &ContainerRuntime,
    section: &str,
    patience: Duration,
) -> Result<Answer, AppError> {
    Answer::ask(runtime, section, "", |arguments| {
        container_runtime::run_script_without_root(
            client,
            ITEMS_SCRIPT,
            arguments,
            Limits::of_output(ITEMS_LIMIT_BYTES).with_silence(patience),
        )
    })
}

/// Все контейнеры сервера без root и с коротким сроком: для проверки по
/// расписанию. Второе значение — уместились ли все.
pub(crate) fn containers_without_root(
    client: &mut SshClient,
    runtime: &ContainerRuntime,
    patience: Duration,
) -> Result<(Vec<Container>, bool), AppError> {
    let answer = read_without_root(client, runtime, "containers", patience)?;
    let parts = answer.parts();
    Ok((parse_containers(&parts), is_whole(&parts)))
}

/// Все контейнеры вместе с их метками, с правами среды: от root, только если она
/// без него недоступна. Второе значение — уместились ли все.
pub(crate) fn labeled_containers(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    patience: Duration,
) -> Result<(Vec<(Container, Value)>, bool), AppError> {
    let answer = if runtime.as_root {
        read_items(client, profile, store, runtime, "labeled", "")?
    } else {
        read_without_root(client, runtime, "labeled", patience)?
    };
    let parts = answer.parts();
    let mut labels: HashMap<_, _> = records(&parts, "states")
        .into_iter()
        .map(|mut state| (json_text(&state, "ID"), state["Labels"].take()))
        .collect();
    let containers = parse_containers(&parts)
        .into_iter()
        .map(|container| {
            let own = labels.remove(&container.id).unwrap_or_default();
            (container, own)
        })
        .collect();
    Ok((containers, is_whole(&parts)))
}

/// Уместились ли в ответ все записи и их состояния.
fn is_whole(parts: &HashMap<&str, Vec<&str>>) -> bool {
    !parts.contains_key("cut") && records(parts, "items").len() <= ITEM_LIMIT
}

/// Контейнер по имени или полному идентификатору; `None` — его нет.
pub(crate) fn container_on(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
    target: &str,
) -> Result<Option<Container>, AppError> {
    let answer = read_items(client, profile, store, runtime, "containers", target)?;
    Ok(parse_containers(&answer.parts()).into_iter().next())
}

/// Строки JSON одной части; строки, которые не JSON, пропускаются.
pub(crate) fn records(parts: &HashMap<&str, Vec<&str>>, name: &str) -> Vec<Value> {
    parts
        .get(name)
        .into_iter()
        .flatten()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Непустой текст поля. `<none>` и `N/A` программа пишет, когда сказать нечего.
pub(crate) fn reported(value: &Value, key: &str) -> Option<String> {
    let text = json_text(value, key);
    (!matches!(text.as_str(), "" | "<none>" | "N/A")).then_some(text)
}

/// Время в секундах Unix. Год 1 и раньше значит «этого ещё не было».
pub(crate) fn moment(text: &str) -> Option<i64> {
    let seconds = DateTime::parse_from_rfc3339(text).ok()?.timestamp();
    (seconds > 0).then_some(seconds)
}

/// Состояние по слову Docker или Podman.
fn container_state(word: &str) -> ContainerState {
    match word {
        "running" => ContainerState::Running,
        "restarting" => ContainerState::Restarting,
        "paused" => ContainerState::Paused,
        "exited" | "stopped" => ContainerState::Exited,
        "created" | "configured" | "initialized" => ContainerState::Created,
        "removing" | "stopping" => ContainerState::Removing,
        "dead" => ContainerState::Dead,
        _ => ContainerState::Other,
    }
}

/// Итог проверки здоровья. Podman 3 и 4 называют поле `Healthcheck`, а у
/// контейнера без проверки пишут пустую строку.
fn health(state: &Value) -> Option<ContainerHealth> {
    let report = state.get("Health").or_else(|| state.get("Healthcheck"))?;
    match report.get("Status")?.as_str()? {
        "healthy" => Some(ContainerHealth::Healthy),
        "unhealthy" => Some(ContainerHealth::Unhealthy),
        "starting" => Some(ContainerHealth::Starting),
        _ => None,
    }
}

/// Контейнеры из частей `items`, `states` и `now`. Контейнер, который исчез
/// между двумя чтениями, пропущен.
pub(crate) fn parse_containers(parts: &HashMap<&str, Vec<&str>>) -> Vec<Container> {
    let now = parts
        .get("now")
        .and_then(|lines| lines.first()?.parse::<i64>().ok());
    let states = records(parts, "states")
        .into_iter()
        .map(|value| (json_text(&value, "ID"), value))
        .collect::<HashMap<_, _>>();
    records(parts, "items")
        .iter()
        .filter_map(|item| {
            let id = json_text(item, "ID");
            let details = states.get(&id)?;
            let state = details.get("State")?;
            let word = json_text(state, "Status");
            let kind = container_state(&word);
            let ended = matches!(
                kind,
                ContainerState::Exited | ContainerState::Dead | ContainerState::Restarting
            );
            let started_at = moment(&json_text(state, "StartedAt"));
            let exit_code = state
                .get("ExitCode")
                .and_then(Value::as_i64)
                .filter(|_| ended)
                .and_then(|code| i32::try_from(code).ok());
            // Пометка о памяти остаётся и у того, кто потерял один из своих
            // процессов, но доработал до конца: это не сбой.
            let out_of_memory =
                exit_code.is_some_and(|code| code != 0) && state["OOMKilled"] == Value::Bool(true);
            Some(Container {
                name: own_name(&json_text(item, "Names")),
                image: json_text(item, "Image"),
                state: kind,
                state_raw: (kind == ContainerState::Other).then_some(word),
                health: health(state),
                started_at,
                running_seconds: started_at
                    .zip(now)
                    .filter(|_| kind == ContainerState::Running)
                    .map(|(started, now)| (now - started).max(0)),
                finished_at: moment(&json_text(state, "FinishedAt")),
                exit_code,
                out_of_memory,
                ports: json_text(item, "Ports")
                    .split(", ")
                    .filter(|port| !port.is_empty())
                    .map(str::to_string)
                    .collect(),
                restart_policy: reported(details, "Restart").filter(|policy| policy != "no"),
                auto_remove: details["AutoRemove"] == Value::Bool(true),
                project: reported(details, "Project"),
                id,
            })
        })
        .collect()
}

/// Собственное имя контейнера. Старый Docker перечисляет рядом имена, под
/// которыми его видят связанные контейнеры: в них есть косая черта.
fn own_name(names: &str) -> String {
    names
        .split(',')
        .find(|name| !name.contains('/'))
        .unwrap_or(names)
        .to_string()
}

/// Строковое поле; пустая строка, если его нет.
pub(crate) fn json_text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Вывод `container_items.sh` на Docker 29, сокращённый.
    const CONTAINERS: &str = r#"M items
{"ID":"aa","Names":"web","Image":"nginx:1","Ports":"0.0.0.0:80-\u003e80/tcp, [::]:80-\u003e80/tcp"}
{"ID":"bb","Names":"db/link,job","Image":"job","Ports":""}
{"ID":"cc","Names":"loop","Image":"loop","Ports":""}
{"ID":"dd","Names":"gone","Image":"gone","Ports":""}
{"ID":"ee","Names":"odd","Image":"odd","Ports":""}
M states
{"ID":"aa","State":{"Status":"running","OOMKilled":true,"ExitCode":0,"StartedAt":"2026-12-24T12:22:18.597011792Z","FinishedAt":"0001-01-01T00:00:00Z","Health":{"Status":"unhealthy"}},"Restart":"unless-stopped","AutoRemove":false,"Project":"shop"}
{"ID":"bb","State":{"Status":"exited","OOMKilled":true,"ExitCode":7,"StartedAt":"2026-12-24T12:22:18Z","FinishedAt":"2026-12-24T15:22:19.5+03:00"},"Restart":"no","AutoRemove":true,"Project":""}
{"ID":"cc","State":{"Status":"restarting","ExitCode":3},"Restart":"always","Project":null}
{"ID":"ee","State":{"Status":"hibernating","Healthcheck":{"Status":""}},"Restart":"","Project":""}
M now
1798114998
M end
"#;

    /// Состояние, время, код и проект читаются из двух частей; исчезнувший
    /// контейнер пропущен, незнакомое слово остаётся словом.
    #[test]
    fn containers_are_read_with_their_state() {
        let items = parse_containers(&sections(CONTAINERS, "M"));
        let names = items.iter().map(|item| item.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["web", "job", "loop", "odd"]);
        let web = &items[0];
        assert_eq!(
            (web.state, web.health, web.exit_code),
            (
                ContainerState::Running,
                Some(ContainerHealth::Unhealthy),
                None
            )
        );
        assert_eq!(
            (web.started_at, web.finished_at),
            (Some(1_798_114_938), None)
        );
        assert_eq!(web.ports, ["0.0.0.0:80->80/tcp", "[::]:80->80/tcp"]);
        assert_eq!(web.restart_policy.as_deref(), Some("unless-stopped"));
        assert_eq!(web.project.as_deref(), Some("shop"));
        let job = &items[1];
        assert_eq!(
            (job.state, job.exit_code),
            (ContainerState::Exited, Some(7))
        );
        assert_eq!(job.finished_at, Some(1_798_114_939));
        assert_eq!(
            (job.health, &job.restart_policy, &job.project),
            (None, &None, &None)
        );
        assert_eq!(
            (items[2].state, items[2].exit_code),
            (ContainerState::Restarting, Some(3))
        );
        // Время работы — по часам сервера; память виновата, только если сбой был.
        assert_eq!((web.running_seconds, web.out_of_memory), (Some(60), false));
        assert_eq!((job.running_seconds, job.out_of_memory), (None, true));
        assert!(!items[2].out_of_memory);
        assert_eq!(items[3].state_raw.as_deref(), Some("hibernating"));
        assert_eq!(items[3].health, None);
        // Без ответа программы контейнер не считается удаляющим себя.
        let removed: Vec<_> = items.iter().map(|item| item.auto_remove).collect();
        assert_eq!(removed, [false, true, false, false]);
    }

    /// Без часов сервера время работы не выдумывается, а от спешащих оно не
    /// становится отрицательным.
    #[test]
    fn the_running_time_needs_the_clock_of_the_server() {
        let silent = CONTAINERS.replace("M now\n1798114998\n", "");
        let ahead = CONTAINERS.replace("1798114998", "1");
        for (text, seconds) in [(silent, None), (ahead, Some(0))] {
            let items = parse_containers(&sections(&text, "M"));
            assert_eq!(items[0].running_seconds, seconds);
        }
    }

    /// Слова Podman значат то же, что слова Docker.
    #[test]
    fn the_words_of_podman_are_understood() {
        for (word, state) in [
            ("stopped", ContainerState::Exited),
            ("configured", ContainerState::Created),
            ("stopping", ContainerState::Removing),
            ("dead", ContainerState::Dead),
        ] {
            assert_eq!(container_state(word), state, "{word}");
        }
    }
}
