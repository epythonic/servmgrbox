//! Проверки файла со списком серверов: формат, выгрузка, сверка и загрузка.

use super::*;
use crate::app_error::Refusal;
use crate::credentials::SecretKind;
use crate::models::ServerDraft;
use crate::server_failure::{ServerField, ServerReason};
use crate::storage::tests::{draft, save, server, TempStore};
use crate::AppError;
use serde_json::{json, Value};
use std::path::PathBuf;
use uuid::Uuid;

const PASSWORD: &str = "file password";

/// Временная папка для файлов списка.
struct Folder(PathBuf);

impl Folder {
    /// Создаёт пустую папку.
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sbx-list-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// Файл в этой папке.
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Файл списка с такими серверами.
    fn list(&self, servers: Vec<FileServer>) -> PathBuf {
        let path = self.file("list");
        let document = Document {
            exported_on: NaiveDate::from_ymd_opt(2026, 12, 28).unwrap(),
            servers,
        };
        fs::write(&path, seal(&document, PASSWORD).unwrap()).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Сервер файла: названные поля поверх обычных.
fn listed(id: &str, fields: Value) -> FileServer {
    let mut server = json!({
        "id": id, "name": id, "host": format!("{id}.example.org"), "port": 22,
        "username": "root", "authMethod": "password",
    });
    for (name, value) in fields.as_object().unwrap() {
        server[name] = value.clone();
    }
    serde_json::from_value(server).unwrap()
}

/// Причина отказа файла.
fn reason<T: std::fmt::Debug>(result: Result<T, AppError>) -> Option<ServerListReason> {
    ServerListFailure::of(&result.unwrap_err()).map(|failure| failure.reason)
}

/// Показывает файл и сразу загружает его.
fn load(store: &Store, path: &Path) -> Result<usize, AppError> {
    let shown = preview(store, path, PASSWORD)?.fingerprint;
    import(store, path, PASSWORD, &shown)
}

/// Сервер списка по имени.
fn named(store: &Store, name: &str) -> ServerProfile {
    let servers = store.list_servers().unwrap();
    servers.into_iter().find(|one| one.name == name).unwrap()
}

/// Список переезжает на другой компьютер вместе с карточками и связями, но без
/// избранного и без секретов; второй раз тот же файл ничего не добавляет.
#[test]
fn a_list_moves_to_another_computer() {
    let (from, to, folder) = (TempStore::new(), TempStore::new(), Folder::new());
    let credentials = from.store.credentials();
    credentials.unlock("master password").unwrap();
    let gate = save(
        &from.store,
        &server(json!({
            "name": "gate", "host": "gate.example.org", "password": "login-secret", "sudoPassword": "sudo-secret",
        })),
    );
    let inner = ServerDraft {
        jump_host_id: Some(gate.id.clone()),
        card: ServerCard {
            responsible: "Анна".to_string(),
            caution: "Не перезапускать".to_string(),
            ..ServerCard::default()
        },
        ..draft("inner")
    };
    save(&from.store, &inner);
    // Мастер-пароль для выгрузки не нужен.
    credentials.lock();
    let path = folder.file("list");
    assert_eq!(export(&from.store, &path, PASSWORD), Ok(2));

    let document = open(&read(&path).unwrap(), PASSWORD).unwrap();
    let text = serde_json::to_string(&document).unwrap();
    assert!(
        !text.contains("secret") && !text.contains("favorite"),
        "{text}"
    );

    let shown = preview(&to.store, &path, PASSWORD).unwrap();
    assert_eq!(
        (shown.added.len(), shown.known.len(), shown.refused.len()),
        (2, 0, 0)
    );
    assert!(to.store.list_servers().unwrap().is_empty());
    assert_eq!(load(&to.store, &path), Ok(2));
    let loaded = named(&to.store, "inner");
    assert_eq!(loaded.jump_host_id, Some(named(&to.store, "gate").id));
    assert_eq!(loaded.card, inner.card);
    assert_eq!(
        (loaded.notes.as_str(), loaded.favorite),
        ("первый сервер", false)
    );
    assert_ne!(loaded.id, inner.id);

    let again = preview(&to.store, &path, PASSWORD).unwrap();
    assert_eq!((again.added.len(), again.known.len()), (0, 2));
    assert!(
        again.known.iter().all(|one| !one.differs),
        "{:?}",
        again.known
    );
    assert_eq!(load(&to.store, &path), Ok(0));
    // Обратно: свои серверы узнают себя в файле с другого компьютера.
    export(&to.store, &path, PASSWORD).unwrap();
    assert_eq!(load(&from.store, &path), Ok(0));
}

/// Путь в домашней папке записан через `~`, прочие остаются как есть.
#[test]
fn a_path_does_not_name_the_user() {
    let home = PathBuf::from("/Users/anna");
    let short = |path| shorten(path, Some(&home));
    assert_eq!(short("/Users/anna/.ssh/work"), "~/.ssh/work");
    assert_eq!(
        short("/Users/annabel/.ssh/work"),
        "/Users/annabel/.ssh/work"
    );
    assert_eq!(short("~/.ssh/work"), "~/.ssh/work");
    assert_eq!(short("/keys/work"), "/keys/work");
    assert_eq!(shorten("/keys/work", Some(Path::new("/"))), "/keys/work");
    assert_eq!(shorten("/keys/work", None), "/keys/work");
}

/// Изменённый где угодно и обрезанный файл не открывается даже частью.
#[test]
fn a_changed_file_does_not_open() {
    let folder = Folder::new();
    let path = folder.list(vec![listed("web", json!({}))]);
    let good = fs::read(&path).unwrap();
    assert!(open(&good, PASSWORD).is_ok());
    let header = FORMAT.magic.len() + 1;
    // Отметка, соль, одноразовое число, начало и конец содержимого.
    for place in [0, header, header + 16, header + 28, good.len() - 1] {
        let mut bad = good.clone();
        bad[place] ^= 1;
        assert!(open(&bad, PASSWORD).is_err(), "byte {place}");
    }
    let mut older = good.clone();
    older[header - 1] = 0;
    assert_eq!(
        reason(open(&older, PASSWORD)),
        Some(ServerListReason::Damaged)
    );
    for (length, expected) in [
        (header, ServerListReason::Damaged),
        (header + 20, ServerListReason::Damaged),
        (good.len() - 1, ServerListReason::NotOpened),
    ] {
        fs::write(&path, &good[..length]).unwrap();
        let opened = read(&path).and_then(|bytes| open(&bytes, PASSWORD));
        assert_eq!(reason(opened), Some(expected), "{length}");
    }
    assert_eq!(
        reason(open(&good, "other password")),
        Some(ServerListReason::NotOpened)
    );
}

/// Чужой, новый и слишком большой файл названы до вопроса о пароле.
#[test]
fn another_file_is_named_before_the_password() {
    let folder = Folder::new();
    let path = folder.file("file");
    let check = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        reason(check_file(&path))
    };
    let newer = [FORMAT.magic, &[FORMAT.version + 1], &[0; 64]].concat();
    assert_eq!(check(&newer), Some(ServerListReason::TooNew));
    assert_eq!(
        check(b"\x89PNG\r\n\x1a\n and the rest"),
        Some(ServerListReason::NotList)
    );
    assert_eq!(
        check(b"SERVERBOX-CREDENTIALS\x01 and the rest"),
        Some(ServerListReason::NotList)
    );
    assert_eq!(check(b""), Some(ServerListReason::NotList));
    assert_eq!(
        reason(check_file(&folder.0)),
        Some(ServerListReason::NotList)
    );
    assert_eq!(
        reason(check_file(&folder.file("none"))),
        Some(ServerListReason::NotRead)
    );
    fs::write(&path, [FORMAT.magic, &[FORMAT.version]].concat()).unwrap();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_len(FILE_LIMIT + 1).unwrap();
    assert_eq!(reason(check_file(&path)), Some(ServerListReason::TooLarge));
    file.set_len(FILE_LIMIT).unwrap();
    assert_eq!(check_file(&path), Ok(()));
}

/// Короткий пароль и незаписанный файл оставляют прежний файл целым.
#[cfg(unix)]
#[test]
fn a_failed_export_keeps_the_previous_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let (temp, folder) = (TempStore::new(), Folder::new());
    save(&temp.store, &draft("web"));
    let path = folder.file("list");
    fs::write(&path, b"previous").unwrap();
    assert_eq!(
        reason(export(&temp.store, &path, "short")),
        Some(ServerListReason::TooShort)
    );
    let mode = |mode| fs::set_permissions(&folder.0, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    if fs::write(folder.file("probe"), b"").is_ok() {
        eprintln!("SKIPPED: root ignores the permissions of a folder");
        return;
    }
    let refused = export(&temp.store, &path, PASSWORD);
    mode(0o700);
    assert_eq!(reason(refused), Some(ServerListReason::NotWritten));
    assert_eq!(fs::read(&path).unwrap(), b"previous");
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    export(&temp.store, &path, PASSWORD).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

/// Часть серверов уже есть, один негоден: остальные добавляются, имеющиеся не
/// меняются, хотя в файле они другие.
#[test]
fn only_new_servers_are_added() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let first = folder.list(vec![listed("web", json!({})), listed("db", json!({}))]);
    assert_eq!(load(&temp.store, &first), Ok(2));
    let before = named(&temp.store, "web");
    let next = folder.list(vec![
        listed("web", json!({ "host": "192.0.2.9", "name": "renamed" })),
        listed("db", json!({})),
        listed("bad", json!({ "port": 70000 })),
        listed("<b>new</b>", json!({ "host": "new.example.org" })),
    ]);
    let shown = preview(&temp.store, &next, PASSWORD).unwrap();
    assert_eq!(shown.exported_on, "2026-12-28");
    let known: Vec<_> = shown
        .known
        .iter()
        .map(|one| (one.name_here.as_str(), one.differs))
        .collect();
    assert_eq!(known, [("web", true), ("db", false)]);
    let refused = &shown.refused[0];
    assert_eq!(
        (refused.server.port, refused.reason, refused.field),
        (70000, ServerReason::BadPort, Some(ServerField::Port))
    );
    assert_eq!(shown.added[0].name, "<b>new</b>");
    assert_eq!(load(&temp.store, &next), Ok(1));
    let after = named(&temp.store, "web");
    assert_eq!(
        (after.host, after.updated_at),
        (before.host, before.updated_at)
    );
}

/// Сервер, заведённый здесь вручную, узнаётся по адресу, и те, кто в файле шёл
/// через его двойника, идут через него. Другой пользователь — другой сервер.
#[test]
fn a_server_made_by_hand_is_recognised() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let gate = save(
        &temp.store,
        &server(json!({ "name": "My gate", "host": "gate.example.org" })),
    );
    let path = folder.list(vec![
        listed("inner", json!({ "jumpHost": "gate" })),
        listed("gate", json!({ "host": "GATE.example.org" })),
        listed(
            "other",
            json!({ "host": "gate.example.org", "username": "anna" }),
        ),
    ]);
    let shown = preview(&temp.store, &path, PASSWORD).unwrap();
    assert_eq!(shown.known[0].name_here, "My gate");
    assert_eq!(load(&temp.store, &path), Ok(2));
    assert_eq!(named(&temp.store, "inner").jump_host_id, Some(gate.id));
    // Второй раз `inner` узнан по номеру, и его промежуточный — тот же.
    let again = preview(&temp.store, &path, PASSWORD).unwrap();
    let inner = again
        .known
        .iter()
        .find(|one| one.name_here == "inner")
        .unwrap();
    assert!(!inner.differs);
}

/// Две записи файла с одним адресом — два сервера, как и там, откуда они выгружены.
#[test]
fn twins_of_one_file_are_both_added() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let twin = json!({ "host": "same.example.org" });
    let path = folder.list(vec![listed("one", twin.clone()), listed("two", twin)]);
    assert_eq!(load(&temp.store, &path), Ok(2));
}

/// Круг, пропавший промежуточный и все, кто за ними, не загружаются и названы.
#[test]
fn a_broken_way_is_refused_with_everyone_behind_it() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let path = folder.list(vec![
        listed("behind", json!({ "jumpHost": "a" })),
        listed("a", json!({ "jumpHost": "b" })),
        listed("b", json!({ "jumpHost": "a" })),
        listed("self", json!({ "jumpHost": "self" })),
        listed("lost", json!({ "jumpHost": "nobody" })),
        listed("bad", json!({ "port": 0 })),
        listed(
            "behind bad",
            json!({ "host": "x.example.org", "jumpHost": "bad" }),
        ),
        listed("fine", json!({})),
    ]);
    let shown = preview(&temp.store, &path, PASSWORD).unwrap();
    let reasons: Vec<_> = shown
        .refused
        .iter()
        .map(|one| (one.server.name.as_str(), one.reason))
        .collect();
    assert_eq!(
        reasons,
        [
            ("behind", ServerReason::JumpRefused),
            ("a", ServerReason::JumpCycle),
            ("b", ServerReason::JumpCycle),
            ("self", ServerReason::JumpCycle),
            ("lost", ServerReason::JumpGone),
            ("bad", ServerReason::BadPort),
            ("behind bad", ServerReason::JumpRefused),
        ]
    );
    assert_eq!(load(&temp.store, &path), Ok(1));
}

/// День, который у коллеги восточнее уже наступил, загрузке не мешает, а далёкий
/// остаётся ошибкой.
#[test]
fn a_day_that_came_earlier_elsewhere_is_accepted() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let today = Local::now().date_naive();
    let checked = |id: &str, days| {
        let day = (today + Days::new(days)).to_string();
        listed(id, json!({ "card": { "backupCheckedOn": day } }))
    };
    let document = Document {
        exported_on: today + Days::new(1),
        servers: vec![checked("east", 1), checked("far", 2)],
    };
    let path = folder.file("list");
    fs::write(&path, seal(&document, PASSWORD).unwrap()).unwrap();
    let shown = preview(&temp.store, &path, PASSWORD).unwrap();
    assert_eq!(shown.added[0].name, "east");
    assert_eq!(shown.refused[0].reason, ServerReason::FutureDate);
}

/// Файл подменили после показа: ничего не загружено.
#[test]
fn a_file_changed_after_the_preview_is_refused() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let path = folder.list(vec![listed("web", json!({}))]);
    let shown = preview(&temp.store, &path, PASSWORD).unwrap();
    folder.list(vec![listed("web", json!({})), listed("db", json!({}))]);
    let refused = import(&temp.store, &path, PASSWORD, &shown.fingerprint);
    assert_eq!(reason(refused), Some(ServerListReason::Changed));
    assert!(temp.store.list_servers().unwrap().is_empty());
}

/// База не приняла один сервер: не добавлен ни один, и причина названа.
#[test]
fn all_or_nothing() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    temp.store
        .connection()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON servers WHEN NEW.name = 'db'
             BEGIN SELECT RAISE(ABORT, 'a test refusal'); END;",
        )
        .unwrap();
    let path = folder.list(vec![listed("web", json!({})), listed("db", json!({}))]);
    let error = load(&temp.store, &path).unwrap_err();
    let failure = crate::server_failure::ServerFailure::of(&error).unwrap();
    assert_eq!(failure.reason, ServerReason::NotWritten);
    assert!(failure.detail.contains("a test refusal"));
    assert!(temp.store.list_servers().unwrap().is_empty());
}

/// Сервер удалили при запертом хранилище и загрузили снова: прежний пароль ему не
/// достаётся, а отпирание стирает его.
#[test]
fn a_deleted_password_does_not_come_back() {
    let (temp, folder) = (TempStore::new(), Folder::new());
    let credentials = temp.store.credentials();
    credentials.unlock("master password").unwrap();
    let old = save(
        &temp.store,
        &server(json!({ "name": "web", "password": "login" })),
    );
    credentials.lock();
    assert!(
        !crate::servers::delete(&temp.store, &old.id)
            .unwrap()
            .secrets_erased
    );
    let path = folder.list(vec![listed(
        &old.id,
        json!({ "name": "web", "host": "192.0.2.66" }),
    )]);
    assert_eq!(load(&temp.store, &path), Ok(1));
    temp.store.unlock_credentials("master password").unwrap();
    let new = named(&temp.store, "web");
    for id in [&new.id, &old.id] {
        assert!(temp
            .store
            .get_secret(id, SecretKind::Password)
            .unwrap()
            .is_none());
    }
}
