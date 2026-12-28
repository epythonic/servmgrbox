//! Файлы Compose на диске: проекты, которые, может быть, ещё не запускались.

use crate::compose::{ComposeFolder, ComposeSearch};
use crate::compose_target::DEFAULT_FILES;
use crate::script_output::{new_mark, sections};
use crate::ssh::with_long_work_client;
use crate::storage::Store;
use crate::AppError;
use std::collections::BTreeMap;
use std::time::Duration;

/// Скрипт поиска; его проверяют и сценарии в `scripts/access/`.
const FILES_SCRIPT: &str = include_str!("../scripts/compose_files.sh");
/// Предел вывода скрипта.
const FILES_LIMIT_BYTES: usize = 1024 * 1024;
/// Сколько файлов читается; сверх этого поиск помечен неполным.
const FILE_LIMIT: usize = 500;
/// Срок поиска на сервере, секунды.
const SEARCH_SECONDS: u32 = 60;
/// Срок молчания: больше срока поиска, чтобы кончался сам поиск, а не связь.
const SEARCH_IDLE: Duration = Duration::from_secs(80);

/// Ищет файлы Compose в домашней папке, `/opt`, `/srv` и `/var/www`. Саму
/// программу не запускает.
///
/// Идёт по соединению для долгой работы: обход большой папки занимает десятки
/// секунд, и состояние проектов не должно его ждать.
pub fn find_files(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ComposeSearch, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, _| {
        let mark = new_mark();
        let output = client.exec_posix_script_bounded_with_timeout(
            FILES_SCRIPT,
            &[
                &mark,
                &(FILE_LIMIT + 1).to_string(),
                &SEARCH_SECONDS.to_string(),
            ],
            FILES_LIMIT_BYTES,
            SEARCH_IDLE,
        )?;
        let parts = sections(&output, &mark);
        let lines = |name| parts.get(name).cloned().unwrap_or_default();
        let files = lines("files");
        Ok(ComposeSearch {
            truncated: files.len() > FILE_LIMIT || !parts.contains_key("done"),
            folders: folders(files.into_iter().take(FILE_LIMIT)),
            roots: lines("roots").into_iter().map(str::to_string).collect(),
        })
    })
}

/// Проекты из путей. В папке с файлом стандартного имени проект один, и
/// остальные файлы названы рядом с ним; без такого файла каждый — сам по себе.
fn folders<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<ComposeFolder> {
    let mut by_directory: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for path in paths {
        if let Some((directory, file)) = path.rsplit_once('/') {
            by_directory.entry(directory).or_default().push(file);
        }
    }
    let mut found = Vec::new();
    for (directory, mut files) in by_directory {
        files.sort_unstable();
        files.dedup();
        let folder = |file: &str, others: Vec<String>| ComposeFolder {
            directory: if directory.is_empty() { "/" } else { directory }.to_string(),
            path: format!("{directory}/{file}"),
            others,
        };
        let main = DEFAULT_FILES.iter().find(|name| files.contains(name));
        match main {
            Some(main) => {
                let others = files
                    .iter()
                    .filter(|file| file != &main)
                    .map(|file| format!("{directory}/{file}"))
                    .collect();
                found.push(folder(main, others));
            }
            // Одни дополнения без основного файла проектом не считаются.
            None => found.extend(
                files
                    .iter()
                    .filter(|file| !file.to_ascii_lowercase().contains("override"))
                    .map(|file| folder(file, Vec::new())),
            ),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Папка с основным файлом — один проект, а необычные имена стоят порознь.
    #[test]
    fn a_folder_is_one_project() {
        let found = folders(
            [
                "/srv/shop/docker-compose.yml",
                "/srv/shop/compose.yml",
                "/srv/shop/docker-compose.prod.yml",
                "/srv/shop/compose.override.yml",
                "/srv/odd/a-compose.yml",
                "/srv/odd/b-compose.yml",
                "/srv/odd/b-compose.override.yml",
                "/compose.yaml",
            ]
            .into_iter(),
        );
        let seen = found
            .iter()
            .map(|item| (item.path.as_str(), item.others.len()))
            .collect::<Vec<_>>();
        assert_eq!(
            seen,
            [
                ("/compose.yaml", 0),
                ("/srv/odd/a-compose.yml", 0),
                ("/srv/odd/b-compose.yml", 0),
                ("/srv/shop/compose.yml", 3),
            ]
        );
        assert_eq!(found[0].directory, "/");
        assert_eq!(found[3].directory, "/srv/shop");
    }
}
