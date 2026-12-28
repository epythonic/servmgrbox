//! Место, занятое образами, контейнерами, томами и кэшем сборки, по словам самой
//! программы контейнеров; общее для «Места на диске» и «Обслуживания».

use crate::container_runtime;
use crate::models::ServerProfile;
use crate::ssh::Limits;
use crate::ssh::{command_error, ContainerRuntime, SshClient, LONG_COMMAND_TIMEOUT};
use crate::storage::Store;
use crate::AppError;
use serde::Serialize;
use serde_json::Value;

/// Образы, контейнеры, тома или кэш сборки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerUsageKind {
    /// Название вида, как его пишет программа: `Images`, `Local Volumes`.
    pub name: String,
    pub count: Option<u64>,
    /// Сколько из них используется.
    pub active: Option<u64>,
    /// Округлённый размер, например `1.2GB`.
    pub size: String,
    pub reclaimable: String,
}

/// Предел ответа: несколько строк.
const LIMIT: usize = 256 * 1024;

/// Спрашивает `system df` с правами, нужными программе. На большом сервере это
/// долго. Внутренняя ошибка — слова программы, которая не ответила.
pub(crate) fn read(
    client: &mut SshClient,
    profile: &ServerProfile,
    store: &Store,
    runtime: &ContainerRuntime,
) -> Result<Result<Vec<ContainerUsageKind>, String>, AppError> {
    let output = container_runtime::run(
        client,
        profile,
        store,
        runtime,
        &format!("{} system df --format '{{{{json .}}}}'", runtime.program),
        Limits::of_output(LIMIT).with_silence(LONG_COMMAND_TIMEOUT),
    )?;
    let kinds = parse(&output.stdout);
    if output.exit_code != 0 || kinds.is_empty() {
        return Ok(Err(command_error(&output)));
    }
    Ok(Ok(kinds))
}

/// Строки JSON, по одной на вид. Размеры — слова программы: она их уже
/// округлила, и складывать их нельзя.
fn parse(output: &str) -> Vec<ContainerUsageKind> {
    output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| {
            let text = |name: &str| match record.get(name) {
                Some(Value::String(text)) => Some(text.trim().to_string()),
                Some(Value::Number(number)) => Some(number.to_string()),
                _ => None,
            };
            Some(ContainerUsageKind {
                name: text("Type").filter(|name| !name.is_empty())?,
                // Podman называет то же число иначе.
                count: text("TotalCount")
                    .or_else(|| text("Total"))
                    .and_then(|count| count.parse().ok()),
                active: text("Active").and_then(|count| count.parse().ok()),
                size: text("Size")?,
                reclaimable: text("Reclaimable")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Числа Docker приходят строками, Podman — числами; размеры остаются
    /// словами программы.
    #[test]
    fn both_programs_are_read() {
        let found = parse(concat!(
            r#"{"Active":"1","Reclaimable":"4.096kB (50%)","Size":"8.192kB","TotalCount":"2","Type":"Containers"}"#,
            "\nWARNING: something\n",
            r#"{"Type":"Images","Total":3,"Active":1,"Size":"1.2GB","Reclaimable":"900MB (75%)"}"#,
        ));
        assert_eq!(
            found,
            [
                ContainerUsageKind {
                    name: "Containers".to_string(),
                    count: Some(2),
                    active: Some(1),
                    size: "8.192kB".to_string(),
                    reclaimable: "4.096kB (50%)".to_string(),
                },
                ContainerUsageKind {
                    name: "Images".to_string(),
                    count: Some(3),
                    active: Some(1),
                    size: "1.2GB".to_string(),
                    reclaimable: "900MB (75%)".to_string(),
                },
            ]
        );
        assert!(parse("").is_empty());
    }
}
