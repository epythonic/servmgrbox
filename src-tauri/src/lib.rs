#![deny(unsafe_code)]

mod account_failure;
mod accounts;
mod agent_login;
mod authorized_keys;
mod cleanup;
mod cleanup_failure;
mod command_failure;
mod command_guard;
mod compose;
mod compose_failure;
mod compose_target;
mod container_failure;
mod container_items;
mod container_runtime;
mod container_usage;
mod containers;
mod crash;
mod credential_failure;
mod credentials;
mod cron_failure;
mod cron_jobs;
mod cron_schedule;
mod dial;
mod disk;
mod file_browser;
mod file_editor;
mod file_failure;
mod file_systems;
mod file_transfer;
mod firewall;
mod firewall_failure;
mod host_name;
mod inventory;
mod journal_access;
mod kernel_address;
mod key_failure;
mod known_hosts;
mod log_failure;
mod log_stream;
mod logs;
mod long_session;
mod memory_load;
mod migrations;
mod models;
mod overview;
mod package_failure;
mod package_manager;
mod package_upgrades;
mod packages;
mod power;
mod power_failure;
mod private_keys;
mod problems;
mod process_failure;
mod process_group;
mod processes;
#[cfg(target_os = "macos")]
mod quit_request;
mod reboot_need;
mod remote_write;
mod saved_commands;
mod script_output;
mod sealed_file;
mod security;
mod security_failure;
mod server_failure;
mod server_files;
mod server_list_failure;
mod server_list_file;
mod server_path;
mod server_summaries;
mod servers;
mod services;
mod socket_items;
mod sockets;
mod ssh;
mod ssh_agent;
mod ssh_config;
mod ssh_config_check;
mod storage;
mod sudo;
mod terminal;
mod terminal_failure;
mod tunnel_failure;
mod tunnels;
mod unit_list;
mod utf8_stream;
mod wildcard;
mod window_place;
mod workspace;

use log_stream::{LogSessions, LogSignal};
use models::*;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use terminal::{TerminalSessions, TerminalSignal};
use zeroize::Zeroizing;

/// Ошибка, которая уходит в интерфейс через границу Tauri IPC. Управление
/// потоком (запрос пароля, проверка ключа хоста) выражено типизированным
/// полем `kind`, а не текстовыми префиксами, которые интерфейсу пришлось бы
/// вылавливать из строк: вывод сервера не может подделать ни один вариант.
#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum AppError {
    Message {
        message: String,
    },
    MasterPasswordRequired {
        message: String,
    },
    MasterPasswordSetupRequired {
        message: String,
    },
    MasterPasswordInvalid {
        message: String,
    },
    HostKeyMismatch {
        host: String,
        port: u16,
        key_type: String,
        old_fingerprints: Vec<String>,
        new_fingerprint: String,
    },
    HostKeyUnknown {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
    },
    UploadConflict {
        paths: Vec<String>,
        count: usize,
    },
    /// Внутри команды случилась паника. Что она успела сделать, неизвестно.
    Crashed {
        message: &'static str,
    },
    /// Операция отменена до того, как что-либо изменила на сервере.
    Cancelled {
        message: String,
    },
    /// Подключиться не удалось; шаг, на котором подключение прервалось,
    /// назначен самим приложением. В `Box`, чтобы редкая и крупная причина
    /// не увеличивала ответ каждой команды.
    ConnectionFailed(Box<ssh::ConnectionFailure>),
    /// Отказ в действии с файлом сервера; причину назначило приложение.
    FileFailed(file_failure::FileFailure),
    /// Отказ в действии со службой сервера; причину назначило приложение.
    ServiceFailed(services::ServiceFailure),
    /// Отказ в действии с контейнером, образом, томом или сетью; причину
    /// назначило приложение.
    ContainerFailed(container_failure::ContainerFailure),
    /// Отказ в действии с проектом Compose; причину назначило приложение.
    ComposeFailed(compose_failure::ComposeFailure),
    /// Отказ в чтении или изменении crontab; причину назначило приложение. В
    /// `Box` по той же причине, что и сбой подключения.
    CronFailed(Box<cron_failure::CronFailure>),
    /// Отказ в чтении или изменении SSH-ключей; причину назначило приложение.
    KeyFailed(Box<key_failure::KeyFailure>),
    /// Отказ в чтении или изменении файрвола; причину назначило приложение.
    FirewallFailed(Box<firewall_failure::FirewallFailure>),
    /// Отказ в чтении или изменении учётной записи или группы; причину
    /// назначило приложение.
    AccountFailed(Box<account_failure::AccountFailure>),
    /// Отказ в чтении или изменении пакетов; причину назначило приложение.
    PackageFailed(Box<package_failure::PackageFailure>),
    /// Отказ туннеля; причину назначило приложение.
    TunnelFailed(Box<tunnel_failure::TunnelFailure>),
    /// Сохранённая команда не записана или не запускалась; причину назначило
    /// приложение.
    CommandFailed(command_failure::CommandFailure),
    /// Отказ в действии с процессом; причину назначило приложение.
    ProcessFailed(process_failure::ProcessFailure),
    /// Отказ в перезагрузке, выключении или их отмене; причину назначило
    /// приложение.
    PowerFailed(power_failure::PowerFailure),
    /// Отказ в очистке; причину назначило приложение.
    CleanupFailed(cleanup_failure::CleanupFailure),
    /// Настройка автоматических обновлений не изменена; причину назначило
    /// приложение.
    SecurityFailed(security_failure::SecurityFailure),
    /// Терминал не открыт или не принял ввод; причину назначило приложение.
    TerminalFailed(terminal_failure::TerminalFailure),
    /// Журнал не открыт.
    LogFailed(log_failure::LogFailure),
    /// Сервер не сохранён или не удалён; причину назначило приложение.
    ServerFailed(server_failure::ServerFailure),
    /// Хранилище паролей не открыто или не изменено; причину назначило приложение.
    CredentialFailed(credential_failure::CredentialFailure),
    /// Список серверов не выгружен или не загружен; причину назначило приложение.
    ServerListFailed(server_list_failure::ServerListFailure),
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostKeyMismatchPayload {
    host: String,
    port: u16,
    key_type: String,
    #[serde(default)]
    old_fingerprints: Vec<String>,
    new_fingerprint: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostKeyUnknownPayload {
    host: String,
    port: u16,
    key_type: String,
    fingerprint: String,
}

#[derive(serde::Deserialize)]
struct UploadConflictPayload {
    paths: Vec<String>,
    count: usize,
}

impl From<String> for AppError {
    fn from(value: String) -> Self {
        // Сравнение целиком: текст с сервера, в котором эти слова встречаются
        // внутри другого сообщения, отменой не считается.
        if value == ssh::OPERATION_CANCELLED {
            return AppError::Cancelled { message: value };
        }
        if let Some(failure) = ssh::ConnectionFailure::parse(&value) {
            return AppError::ConnectionFailed(Box::new(failure));
        }
        if let Some(failure) = file_failure::FileFailure::parse(&value) {
            return AppError::FileFailed(failure);
        }
        if let Some(failure) = services::ServiceFailure::parse(&value) {
            return AppError::ServiceFailed(failure);
        }
        if let Some(failure) = container_failure::ContainerFailure::parse(&value) {
            return AppError::ContainerFailed(failure);
        }
        if let Some(failure) = compose_failure::ComposeFailure::parse(&value) {
            return AppError::ComposeFailed(failure);
        }
        if let Some(failure) = cron_failure::CronFailure::parse(&value) {
            return AppError::CronFailed(Box::new(failure));
        }
        if let Some(failure) = key_failure::KeyFailure::parse(&value) {
            return AppError::KeyFailed(Box::new(failure));
        }
        if let Some(failure) = firewall_failure::FirewallFailure::parse(&value) {
            return AppError::FirewallFailed(Box::new(failure));
        }
        if let Some(failure) = account_failure::AccountFailure::parse(&value) {
            return AppError::AccountFailed(Box::new(failure));
        }
        if let Some(failure) = package_failure::PackageFailure::parse(&value) {
            return AppError::PackageFailed(Box::new(failure));
        }
        if let Some(failure) = tunnel_failure::TunnelFailure::parse(&value) {
            return AppError::TunnelFailed(Box::new(failure));
        }
        if let Some(failure) = command_failure::CommandFailure::parse(&value) {
            return AppError::CommandFailed(failure);
        }
        if let Some(failure) = process_failure::ProcessFailure::parse(&value) {
            return AppError::ProcessFailed(failure);
        }
        if let Some(failure) = power_failure::PowerFailure::parse(&value) {
            return AppError::PowerFailed(failure);
        }
        if let Some(failure) = cleanup_failure::CleanupFailure::parse(&value) {
            return AppError::CleanupFailed(failure);
        }
        if let Some(failure) = security_failure::SecurityFailure::parse(&value) {
            return AppError::SecurityFailed(failure);
        }
        if let Some(failure) = terminal_failure::TerminalFailure::parse(&value) {
            return AppError::TerminalFailed(failure);
        }
        if let Some(failure) = log_failure::LogFailure::parse(&value) {
            return AppError::LogFailed(failure);
        }
        if let Some(failure) = server_failure::ServerFailure::parse(&value) {
            return AppError::ServerFailed(failure);
        }
        if let Some(failure) = credential_failure::CredentialFailure::parse(&value) {
            return AppError::CredentialFailed(failure);
        }
        if let Some(failure) = server_list_failure::ServerListFailure::parse(&value) {
            return AppError::ServerListFailed(failure);
        }
        if let Some(payload) = value.strip_prefix("HOST_KEY_MISMATCH:") {
            if let Ok(parsed) = serde_json::from_str::<HostKeyMismatchPayload>(payload) {
                return AppError::HostKeyMismatch {
                    host: parsed.host,
                    port: parsed.port,
                    key_type: parsed.key_type,
                    old_fingerprints: parsed.old_fingerprints,
                    new_fingerprint: parsed.new_fingerprint,
                };
            }
        }
        if let Some(payload) = value.strip_prefix("HOST_KEY_UNKNOWN:") {
            if let Ok(parsed) = serde_json::from_str::<HostKeyUnknownPayload>(payload) {
                return AppError::HostKeyUnknown {
                    host: parsed.host,
                    port: parsed.port,
                    key_type: parsed.key_type,
                    fingerprint: parsed.fingerprint,
                };
            }
        }
        if let Some(payload) = value.strip_prefix("UPLOAD_CONFLICT:") {
            if let Ok(parsed) = serde_json::from_str::<UploadConflictPayload>(payload) {
                return AppError::UploadConflict {
                    paths: parsed.paths,
                    count: parsed.count,
                };
            }
        }
        /// Строит типизированную ошибку из текста после служебной отметки.
        type FromMarker = fn(String) -> AppError;
        const MARKERS: [(&str, FromMarker); 3] = [
            ("MASTER_PASSWORD_SETUP_REQUIRED:", |message| {
                AppError::MasterPasswordSetupRequired { message }
            }),
            ("MASTER_PASSWORD_REQUIRED:", |message| {
                AppError::MasterPasswordRequired { message }
            }),
            ("MASTER_PASSWORD_INVALID:", |message| {
                AppError::MasterPasswordInvalid { message }
            }),
        ];
        for (marker, build) in MARKERS {
            if let Some(rest) = value.strip_prefix(marker) {
                return build(rest.trim().to_string());
            }
        }
        AppError::Message { message: value }
    }
}

impl From<&str> for AppError {
    fn from(value: &str) -> Self {
        AppError::from(value.to_string())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub store: storage::Store,
    pub terminals: TerminalSessions,
    pub log_streams: LogSessions,
}

impl AppState {
    /// Открывает данные приложения из его папки.
    fn open(data_path: &Path) -> Result<Self, StartupError> {
        Ok(Self {
            store: storage::Store::open(
                &data_path.join("servmgrbox.sqlite3"),
                &data_path.join("servmgrbox.credentials"),
            )?,
            terminals: Arc::new(Mutex::new(HashMap::new())),
            log_streams: Arc::new(Mutex::new(HashMap::new())),
        })
    }
}

/// Ошибка, с которой приложение запустилось; `None`, если данные открылись.
struct StartupStatus(Option<StartupError>);

/// Первая команда интерфейса: можно ли работать дальше. Если вернулась ошибка,
/// состояния приложения нет, и другие команды вызывать нельзя.
#[tauri::command]
fn get_startup_error(status: State<'_, StartupStatus>) -> Option<StartupError> {
    status.0.clone()
}

/// Вкладки, открытые в прошлый раз.
#[tauri::command]
fn get_workspace(state: State<'_, AppState>) -> Result<WorkspaceState, AppError> {
    Ok(workspace::load(&state.store)?)
}

/// Сохраняет открытые вкладки, заменяя прежние.
#[tauri::command]
fn save_workspace(state: State<'_, AppState>, workspace: WorkspaceState) -> Result<(), AppError> {
    Ok(workspace::save(&state.store, &workspace)?)
}

/// Настройки вида: язык, тема, масштаб, дерево.
#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, AppError> {
    Ok(workspace::load_settings(&state.store)?)
}

/// Сохраняет настройки вида, заменяя прежние.
#[tauri::command]
fn save_settings(state: State<'_, AppState>, settings: AppSettings) -> Result<(), AppError> {
    Ok(workspace::save_settings(&state.store, &settings)?)
}

/// Есть ли хранилище паролей и открыто ли оно.
#[tauri::command]
fn get_credential_status(state: State<'_, AppState>) -> CredentialStatus {
    state.store.credentials().status()
}

/// Открывает хранилище паролей или назначает мастер-пароль будущему.
#[tauri::command]
fn unlock_credentials(
    state: State<'_, AppState>,
    master_password: String,
) -> Result<CredentialStatus, AppError> {
    let master_password = Zeroizing::new(master_password);
    Ok(state.store.unlock_credentials(master_password.as_str())?)
}

/// Запирает хранилище паролей; открытые соединения работают дальше.
#[tauri::command]
fn lock_credentials(state: State<'_, AppState>) -> CredentialStatus {
    state.store.credentials().lock()
}

/// Приложением пользуются: срок, после которого хранилище паролей запрётся
/// само, начинается заново.
#[tauri::command]
fn note_use(state: State<'_, AppState>) {
    state.store.credentials().note_use();
}

/// Меняет мастер-пароль; соединений не касается.
#[tauri::command]
fn change_master_password(
    state: State<'_, AppState>,
    current_password: String,
    new_password: String,
) -> Result<CredentialStatus, AppError> {
    let current_password = Zeroizing::new(current_password);
    let new_password = Zeroizing::new(new_password);
    Ok(state
        .store
        .credentials()
        .change_master_password(current_password.as_str(), new_password.as_str())?)
}

/// Удаляет все сохранённые секреты. Подтверждение спрашивает интерфейс.
#[tauri::command]
fn reset_credentials(state: State<'_, AppState>) -> Result<CredentialStatus, AppError> {
    Ok(state.store.credentials().reset()?)
}

/// Сохранённые серверы: избранные впереди, дальше по имени.
#[tauri::command]
fn list_servers(state: State<'_, AppState>) -> Result<Vec<ServerProfile>, AppError> {
    Ok(state.store.list_servers()?)
}

/// Ключи и записи `~/.ssh/config` для формы сервера. Только читает.
#[tauri::command]
fn read_ssh_sources() -> SshSources {
    let ssh_dir = ssh::expand_path("~/.ssh");
    SshSources {
        keys: private_keys::list(&ssh_dir),
        entries: ssh_config::read(&ssh_dir),
    }
}

/// Что за файл указан закрытым ключом; содержимое в ответ не попадает.
#[tauri::command]
fn inspect_private_key(path: String) -> KeyFileCheck {
    private_keys::inspect(&ssh::expand_path(&path))
}

/// Ключи агента по этому адресу, а без него — системного агента. К серверам не
/// обращается; ждёт ответа не дольше десяти секунд. `known` — ключ, уже
/// выбранный в форме.
#[tauri::command]
fn list_agent_keys(path: Option<String>, known: Option<String>) -> AgentKeys {
    let path = path.as_deref().map(str::trim);
    ssh_agent::list(path.filter(|path| !path.is_empty()), known.as_deref())
}

/// Какие секреты сервера сохранены; `None`, если хранилище заперто.
#[tauri::command]
fn get_saved_secrets(state: State<'_, AppState>, server_id: String) -> Option<SavedSecrets> {
    state.store.credentials().saved(&server_id)
}

/// У каких серверов сохранение этого черновика закроет соединения. Ничего не
/// меняет.
#[tauri::command]
fn get_server_change_effect(
    state: State<'_, AppState>,
    draft: ServerDraft,
) -> Result<Vec<String>, AppError> {
    Ok(servers::save_effect(&state.store, &draft)?)
}

/// У каких серверов соединения закроет удаление этого. Ничего не меняет.
#[tauri::command]
fn get_server_delete_effect(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<String>, AppError> {
    Ok(servers::delete_effect(&state.store, &server_id)?)
}

/// Сохраняет сервер вместе с секретами и закрывает соединения, которые относились
/// к прежним настройкам.
#[tauri::command]
fn save_server(
    state: State<'_, AppState>,
    draft: ServerDraft,
) -> Result<ServerSaveResult, AppError> {
    let saved = servers::save(&state.store, &draft)?;
    close_server_activity(&state, &saved.invalidated_server_ids)?;
    Ok(saved)
}

/// Удаляет сервер, а затем закрывает его соединения и соединения тех, кто ходил
/// через него.
#[tauri::command]
fn delete_server(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<ServerDeleteResult, AppError> {
    let deleted = servers::delete(&state.store, &server_id)?;
    close_server_activity(&state, &deleted.invalidated_server_ids)?;
    Ok(deleted)
}

/// Выгружает список серверов в зашифрованный файл; отвечает, сколько их в нём.
#[tauri::command]
fn export_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
) -> Result<usize, AppError> {
    let password = Zeroizing::new(password);
    Ok(server_list_file::export(&state.store, &path, &password)?)
}

/// Отказывает, если это не файл со списком серверов: пароль тогда не спрашивают.
#[tauri::command]
fn check_server_list(path: PathBuf) -> Result<(), AppError> {
    Ok(server_list_file::check_file(&path)?)
}

/// Показывает, что в файле со списком серверов. Ничего не меняет.
#[tauri::command]
fn preview_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
) -> Result<ServerListPreview, AppError> {
    let password = Zeroizing::new(password);
    Ok(server_list_file::preview(&state.store, &path, &password)?)
}

/// Добавляет новые серверы из показанного файла; отвечает, сколько их.
#[tauri::command]
fn import_server_list(
    state: State<'_, AppState>,
    path: PathBuf,
    password: String,
    fingerprint: String,
) -> Result<usize, AppError> {
    let password = Zeroizing::new(password);
    Ok(server_list_file::import(
        &state.store,
        &path,
        &password,
        &fingerprint,
    )?)
}

/// Закрывает всё, что открыто на этих серверах.
fn close_server_activity(state: &AppState, server_ids: &[String]) -> Result<(), AppError> {
    for server_id in server_ids {
        tunnels::stop_server(server_id);
        log_stream::close_server(&state.log_streams, server_id);
        terminal::close_server(&state.terminals, server_id);
        ssh::disconnect_server(server_id)?;
    }
    Ok(())
}

/// Задачи подключённого пользователя и системные задачи.
#[tauri::command]
fn list_cron_jobs(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<CronList, AppError> {
    Ok(cron_jobs::list(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Ближайшие запуски введённого расписания; к серверу не обращается.
#[tauri::command]
fn forecast_cron_schedule(
    schedule: String,
    program: cron_schedule::CronKind,
    clock: Option<String>,
    elapsed: u32,
) -> Result<CronForecast, AppError> {
    Ok(cron_jobs::forecast(
        &schedule,
        program,
        clock.as_deref(),
        elapsed,
    )?)
}

/// Добавляет или изменяет задачу в личном crontab пользователя. Остальные
/// строки crontab не меняются; при расхождении с сервером ничего не пишется.
#[tauri::command]
fn save_cron_job(
    state: State<'_, AppState>,
    server_id: String,
    input: CronJobInput,
    operation_id: Option<String>,
) -> Result<CronWriteResult, AppError> {
    Ok(cron_jobs::save(
        &state.store,
        &server_id,
        &input,
        operation_id.as_deref(),
    )?)
}

/// Включает, отключает или удаляет задачу в личном crontab пользователя.
#[tauri::command]
fn run_cron_action(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    action: CronAction,
    operation_id: Option<String>,
) -> Result<CronWriteResult, AppError> {
    Ok(cron_jobs::run_action(
        &state.store,
        &server_id,
        &id,
        action,
        operation_id.as_deref(),
    )?)
}

/// Установленные пакеты, обновления и занятость менеджера.
#[tauri::command]
fn read_packages(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<PackageState, AppError> {
    Ok(packages::state(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Пакеты репозиториев, в имени которых есть текст запроса.
#[tauri::command]
fn search_packages(
    state: State<'_, AppState>,
    server_id: String,
    query: String,
    operation_id: Option<String>,
) -> Result<PackageSearch, AppError> {
    Ok(packages::search(
        &state.store,
        &server_id,
        &query,
        operation_id.as_deref(),
    )?)
}

/// Сведения о пакете.
#[tauri::command]
fn read_package(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<PackageDetails, AppError> {
    Ok(packages::details(
        &state.store,
        &server_id,
        &name,
        operation_id.as_deref(),
    )?)
}

/// План изменения пакетов для вопроса; ничего не меняет.
#[tauri::command]
fn plan_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    operation_id: Option<String>,
) -> Result<PackagePlan, AppError> {
    Ok(packages::plan(
        &state.store,
        &server_id,
        &change,
        operation_id.as_deref(),
    )?)
}

/// Изменяет пакеты, если план сервера состоит из тех же строк, что `lines`.
#[tauri::command]
fn run_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    lines: Vec<String>,
    operation_id: Option<String>,
) -> Result<PackageOutcome, AppError> {
    Ok(packages::change(
        &state.store,
        &server_id,
        &change,
        &lines,
        operation_id.as_deref(),
    )?)
}

/// Исход изменения, которого приложение не дождалось; только читает.
#[tauri::command]
fn check_package_change(
    state: State<'_, AppState>,
    server_id: String,
    change: PackageChange,
    plan: PackagePlan,
    operation_id: Option<String>,
) -> Result<PackageOutcome, AppError> {
    Ok(packages::check(
        &state.store,
        &server_id,
        &change,
        &plan,
        operation_id.as_deref(),
    )?)
}

/// Обновляет на сервере списки репозиториев.
#[tauri::command]
fn refresh_package_lists(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ListsRefresh, AppError> {
    Ok(packages::refresh(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Пользователи и группы сервера.
#[tauri::command]
fn read_accounts(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccountList, AppError> {
    Ok(accounts::list(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Может ли каждый пользователь войти; без root — «неизвестно» с причиной.
#[tauri::command]
fn read_account_logins(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccountLogins, AppError> {
    Ok(accounts::logins(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Проверяет поля нового пользователя; к серверу не обращается.
#[tauri::command]
fn check_new_account(input: NewAccount) -> Result<(), AppError> {
    Ok(accounts::check_new(&input)?)
}

/// Создаёт пользователя; без пароля — со входом только по ключу.
#[tauri::command]
fn create_account(
    state: State<'_, AppState>,
    server_id: String,
    input: NewAccount,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::create(
        &state.store,
        &server_id,
        &input,
        operation_id.as_deref(),
    )?)
}

/// Описывает, что удалится вместе с пользователем; ничего не меняет.
#[tauri::command]
fn plan_account_removal(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<AccountRemovalPlan, AppError> {
    Ok(accounts::removal_plan(
        &state.store,
        &server_id,
        &name,
        operation_id.as_deref(),
    )?)
}

/// Удаляет пользователя, если UID и каталог прежние; каталог стирает только с
/// `erase_home`.
#[tauri::command]
fn remove_account(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    home: String,
    erase_home: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::remove(
        &state.store,
        &server_id,
        &name,
        uid,
        &home,
        erase_home,
        operation_id.as_deref(),
    )?)
}

/// Закрывает пользователю вход или возвращает его.
#[tauri::command]
fn set_account_lock(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    locked: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::set_lock(
        &state.store,
        &server_id,
        &name,
        uid,
        locked,
        operation_id.as_deref(),
    )?)
}

/// Меняет пароль; пользователю соединения — только с `accept_own_password`.
#[tauri::command]
fn set_account_password(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    password: String,
    accept_own_password: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    let password = Zeroizing::new(password);
    Ok(accounts::set_password(
        &state.store,
        &server_id,
        &name,
        uid,
        &password,
        accept_own_password,
        operation_id.as_deref(),
    )?)
}

/// Меняет оболочку, если сейчас она `expected`.
#[tauri::command]
fn set_account_shell(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    uid: u32,
    expected: String,
    shell: String,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::set_shell(
        &state.store,
        &server_id,
        &name,
        uid,
        &expected,
        &shell,
        operation_id.as_deref(),
    )?)
}

/// Заменяет дополнительные группы, если сейчас их ровно `expected`.
#[tauri::command]
fn change_account_groups(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    expected: Vec<String>,
    groups: Vec<String>,
    accept_admin_loss: bool,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::set_groups(
        &state.store,
        &server_id,
        &name,
        &expected,
        &groups,
        accept_admin_loss,
        operation_id.as_deref(),
    )?)
}

/// Создаёт обычную группу.
#[tauri::command]
fn create_account_group(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::create_group(
        &state.store,
        &server_id,
        &name,
        operation_id.as_deref(),
    )?)
}

/// Удаляет группу, если её GID прежний.
#[tauri::command]
fn delete_account_group(
    state: State<'_, AppState>,
    server_id: String,
    name: String,
    gid: u32,
    operation_id: Option<String>,
) -> Result<AccountOutcome, AppError> {
    Ok(accounts::delete_group(
        &state.store,
        &server_id,
        &name,
        gid,
        operation_id.as_deref(),
    )?)
}

/// Запущенные проекты Compose с состоянием служб.
#[tauri::command]
fn list_compose_projects(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ComposeList, AppError> {
    Ok(compose::projects::list_projects(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Файлы Compose на диске сервера.
#[tauri::command]
fn find_compose_files(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ComposeSearch, AppError> {
    Ok(compose::files::find_files(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Службы из файлов проекта Compose и что изменит их применение.
#[tauri::command]
fn read_compose_project(
    state: State<'_, AppState>,
    server_id: String,
    target: ComposeTarget,
    operation_id: Option<String>,
) -> Result<ComposeProfile, AppError> {
    Ok(compose::profile::read_profile(
        &state.store,
        &server_id,
        &target,
        operation_id.as_deref(),
    )?)
}

/// Действие с проектом Compose или его службой; возвращает, чем оно кончилось.
#[tauri::command]
fn run_compose_action(
    state: State<'_, AppState>,
    server_id: String,
    request: ComposeActionRequest,
    operation_id: Option<String>,
) -> Result<ComposeOutcome, AppError> {
    Ok(compose::actions::run_action(
        &state.store,
        &server_id,
        &request,
        operation_id.as_deref(),
    )?)
}

/// Файрвол сервера, его правила и то, открыт ли порт SSH-соединения. Без
/// прав root отвечает, что состояние неизвестно, а не ошибкой.
#[tauri::command]
fn read_firewall(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallState, AppError> {
    Ok(firewall::read(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// План включения файрвола: порт SSH и правило, которое будет добавлено.
/// На сервере ничего не меняет.
#[tauri::command]
fn firewall_enable_plan(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallEnablePlan, AppError> {
    Ok(firewall::enable_plan(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Проверяет правило файрвола до отправки. Местная команда: к серверу не
/// обращается.
#[tauri::command]
fn check_firewall_rule(rule: NewFirewallRule) -> Result<FirewallRuleCheck, AppError> {
    Ok(firewall::check_rule(&rule)?)
}

/// Добавляет правило файрвола для порта. `accept_ssh_risk` — отдельное
/// согласие на запрет порта текущего SSH-соединения.
#[tauri::command]
fn add_firewall_rule(
    state: State<'_, AppState>,
    server_id: String,
    rule: NewFirewallRule,
    accept_ssh_risk: Option<bool>,
    operation_id: Option<String>,
) -> Result<FirewallRuleResult, AppError> {
    Ok(firewall::add_rule(
        &state.store,
        &server_id,
        &rule,
        accept_ssh_risk.unwrap_or(false),
        operation_id.as_deref(),
    )?)
}

/// Удаляет правило файрвола по его тексту. `accept_ssh_risk` — отдельное
/// согласие на удаление правила, которое держит открытым порт SSH.
#[tauri::command]
fn remove_firewall_rule(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    accept_ssh_risk: Option<bool>,
    operation_id: Option<String>,
) -> Result<FirewallRuleResult, AppError> {
    Ok(firewall::remove_rule(
        &state.store,
        &server_id,
        &id,
        accept_ssh_risk.unwrap_or(false),
        operation_id.as_deref(),
    )?)
}

/// Включает файрвол с откатом по сроку. `expected_ssh_port` — порт из плана,
/// который видел пользователь.
#[tauri::command]
fn enable_firewall(
    state: State<'_, AppState>,
    server_id: String,
    expected_ssh_port: Option<u32>,
    operation_id: Option<String>,
) -> Result<FirewallActionResult, AppError> {
    Ok(firewall::enable_now(
        &state.store,
        &server_id,
        expected_ssh_port,
        operation_id.as_deref(),
    )?)
}

/// Выключает файрвол: все порты сервера становятся открытыми.
#[tauri::command]
fn disable_firewall(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<FirewallActionResult, AppError> {
    Ok(firewall::disable_now(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Ключи подключённого пользователя и то, как их поймёт sshd. `settings` —
/// настройки, прочитанные `read_key_settings`; без них о части ключей сказать
/// нечего.
#[tauri::command]
fn list_authorized_keys(
    state: State<'_, AppState>,
    server_id: String,
    settings: Option<SshdSettings>,
    operation_id: Option<String>,
) -> Result<KeyList, AppError> {
    Ok(authorized_keys::list(
        &state.store,
        &server_id,
        settings.as_ref(),
        operation_id.as_deref(),
    )?)
}

/// Настройки sshd для подключённого пользователя. Нужен root; без него ответ —
/// «неизвестны» с причиной, а не ошибка.
#[tauri::command]
fn read_key_settings(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<KeySettings, AppError> {
    Ok(authorized_keys::settings(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Разбирает ключ, который пользователь ещё вводит. К серверу не обращается.
#[tauri::command]
fn inspect_public_key(text: String) -> Result<KeyPreview, AppError> {
    Ok(authorized_keys::inspect(&text)?)
}

/// Добавляет ключ в файл подключённого пользователя.
#[tauri::command]
fn add_authorized_key(
    state: State<'_, AppState>,
    server_id: String,
    key: String,
    operation_id: Option<String>,
) -> Result<KeyAddResult, AppError> {
    Ok(authorized_keys::add(
        &state.store,
        &server_id,
        &key,
        operation_id.as_deref(),
    )?)
}

/// Удаляет ключ по идентификатору строки из списка. `accepted` — опасности, с
/// которыми пользователь согласился; если их больше, ничего не пишется.
#[tauri::command]
fn remove_authorized_key(
    state: State<'_, AppState>,
    server_id: String,
    id: String,
    accepted: Vec<KeyRisk>,
    settings: Option<SshdSettings>,
    operation_id: Option<String>,
) -> Result<KeyRemoveResult, AppError> {
    Ok(authorized_keys::remove(
        &state.store,
        &server_id,
        &id,
        &accepted,
        settings.as_ref(),
        operation_id.as_deref(),
    )?)
}

/// Какие исправления безопасности ждут и ставятся ли они сами.
#[tauri::command]
fn get_security_state(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SecurityState, AppError> {
    Ok(security::state(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Часть признаков, по которым видно, что с сервером не так. Идёт по расписанию
/// и от root ничего не выполняет.
#[tauri::command]
fn read_problem_signals(
    state: State<'_, AppState>,
    server_id: String,
    part: ProblemPart,
    operation_id: Option<String>,
) -> Result<ProblemSignals, AppError> {
    Ok(problems::read(
        &state.store,
        &server_id,
        part,
        operation_id.as_deref(),
    )?)
}

/// Проблемы, которые пользователь скрыл, на всех серверах.
#[tauri::command]
fn get_hidden_problems(state: State<'_, AppState>) -> Result<Vec<HiddenProblem>, AppError> {
    Ok(problems::hidden::list(&state.store)?)
}

/// Скрывает проблему сервера с её уровнем; без уровня — возвращает.
#[tauri::command]
fn set_hidden_problem(
    state: State<'_, AppState>,
    server_id: String,
    problem: String,
    level: Option<ProblemLevel>,
) -> Result<(), AppError> {
    Ok(problems::hidden::set(
        &state.store,
        &server_id,
        &problem,
        level,
    )?)
}

/// Последнее известное о состоянии серверов: для списка серверов.
#[tauri::command]
fn get_server_summaries(state: State<'_, AppState>) -> Result<Vec<SavedSummary>, AppError> {
    Ok(server_summaries::list(&state.store)?)
}

/// Запоминает сводку сервера, если он всё ещё на том адресе, где её получили.
#[tauri::command]
fn save_server_summary(
    state: State<'_, AppState>,
    server_id: String,
    address: SummaryAddress,
    summary: ServerSummary,
) -> Result<(), AppError> {
    Ok(server_summaries::save(
        &state.store,
        &server_id,
        &address,
        &summary,
    )?)
}

/// Опись всех серверов, какой её прочитали в последний раз. К серверам не
/// обращается.
#[tauri::command]
fn get_inventory(state: State<'_, AppState>) -> Result<Vec<InventoryRecord>, AppError> {
    Ok(inventory::records::list(&state.store)?)
}

/// Последние неудачные визиты обхода: они видны рядом с описью и после перезапуска.
#[tauri::command]
fn get_server_visits(state: State<'_, AppState>) -> Result<Vec<VisitRecord>, AppError> {
    Ok(inventory::visits::list(&state.store)?)
}

/// Что известно об обходе заранее. С `secrets` просит отпереть хранилище, если оно
/// кому-то из серверов нужно; сама ни к кому не подключается.
#[tauri::command]
fn plan_visits(state: State<'_, AppState>, secrets: bool) -> Result<Vec<VisitPlan>, AppError> {
    Ok(inventory::visit::plan(&state.store, secrets)?)
}

/// Один визит обхода: подключиться, прочитать опись и отключиться. Вопросов не
/// задаёт: то, что решает пользователь, возвращается итогом. `open` — в плане сервер
/// был подключён, и входить на него заново нельзя.
#[tauri::command]
fn visit_server(
    state: State<'_, AppState>,
    server_id: String,
    open: bool,
    operation_id: Option<String>,
) -> Result<VisitOutcome, AppError> {
    Ok(inventory::visit::visit(
        &state.store,
        &server_id,
        open,
        operation_id.as_deref(),
    )?)
}

/// Читает и запоминает часть описи подключённого сервера. `as_root` ставит только
/// просьба пользователя. `None` — сервер тем временем сменил адрес или удалён.
#[tauri::command]
fn read_inventory_part(
    state: State<'_, AppState>,
    server_id: String,
    part: InventoryPart,
    as_root: bool,
    operation_id: Option<String>,
) -> Result<Option<InventoryRecord>, AppError> {
    Ok(inventory::read_part(
        &state.store,
        &server_id,
        part,
        as_root,
        operation_id.as_deref(),
    )?)
}

/// Какие программы работают с файлами, которые уже заменены обновлением.
#[tauri::command]
fn get_outdated_programs(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<OutdatedPrograms, AppError> {
    Ok(security::outdated(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Включает или выключает автоматические обновления. Нужен root.
#[tauri::command]
fn set_auto_updates(
    state: State<'_, AppState>,
    server_id: String,
    enabled: bool,
    operation_id: Option<String>,
) -> Result<AutoUpdatesOutcome, AppError> {
    Ok(security::set_auto_updates(
        &state.store,
        &server_id,
        enabled,
        operation_id.as_deref(),
    )?)
}

/// Что назначено на сервере, что ему помешает и нужна ли перезагрузка.
#[tauri::command]
fn get_power_state(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<PowerState, AppError> {
    Ok(power::state(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Вернётся ли доступ к серверу после перезагрузки. Ничего не меняет, нужен root.
#[tauri::command]
fn check_access_after_reboot(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<AccessForecast, AppError> {
    Ok(power::forecast(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Назначает или сразу начинает перезагрузку или выключение сервера.
#[tauri::command]
fn change_power(
    state: State<'_, AppState>,
    server_id: String,
    request: PowerRequest,
    operation_id: Option<String>,
) -> Result<PowerOutcome, AppError> {
    Ok(power::change(
        &state.store,
        &server_id,
        &request,
        operation_id.as_deref(),
    )?)
}

/// Отменяет назначенное, если на сервере всё ещё назначено `plan`.
#[tauri::command]
fn cancel_power(
    state: State<'_, AppState>,
    server_id: String,
    plan: PowerPlan,
    operation_id: Option<String>,
) -> Result<PowerState, AppError> {
    Ok(power::cancel(
        &state.store,
        &server_id,
        &plan,
        operation_id.as_deref(),
    )?)
}

/// Подключается к серверу отдельным соединением и читает признак загрузки.
#[tauri::command]
fn probe_boot(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<BootSign, AppError> {
    Ok(power::probe(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Сколько места могут освободить готовые очистки.
#[tauri::command]
fn get_cleanup_sizes(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<CleanupSizes, AppError> {
    Ok(cleanup::sizes(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Выполняет готовую очистку и измеряет, что она освободила.
#[tauri::command]
fn run_cleanup(
    state: State<'_, AppState>,
    server_id: String,
    job: CleanupJob,
    operation_id: Option<String>,
) -> Result<CleanupOutcome, AppError> {
    Ok(cleanup::run(
        &state.store,
        &server_id,
        &job,
        operation_id.as_deref(),
    )?)
}

/// Сохранённые команды сервера вместе с общими для всех.
#[tauri::command]
fn get_saved_commands(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<SavedCommand>, AppError> {
    Ok(state.store.list_saved_commands(&server_id)?)
}

/// Проверяет и сохраняет команду.
#[tauri::command]
fn save_saved_command(
    state: State<'_, AppState>,
    input: SavedCommandInput,
) -> Result<SavedCommand, AppError> {
    let input = saved_commands::check(&input).map_err(AppError::CommandFailed)?;
    Ok(state.store.save_saved_command(&input)?)
}

/// Удаляет сохранённую команду. Идущий запуск не прерывается.
#[tauri::command]
fn delete_saved_command(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    Ok(state.store.delete_saved_command(&id)?)
}

/// Строка, которой ту же команду запускает терминал.
#[tauri::command]
fn get_terminal_command(command: String, as_root: bool) -> Result<String, AppError> {
    saved_commands::for_terminal(&command, as_root).map_err(AppError::CommandFailed)
}

/// Выполняет на сервере текст команды, который видел пользователь, и отвечает,
/// чем она закончилась. Вывод по ходу приходит событием `command-output`;
/// отмена операции останавливает команду.
#[tauri::command]
fn run_saved_command(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    command: String,
    as_root: bool,
    operation_id: Option<String>,
) -> Result<CommandRun, AppError> {
    Ok(saved_commands::run(
        &state.store,
        &server_id,
        &command,
        as_root,
        operation_id.as_deref(),
        // Потерянное событие ничего не портит: итог принесёт весь вывод.
        &|output| {
            let _ = app.emit("command-output", output);
        },
    )?)
}

/// Сохранённые туннели сервера.
#[tauri::command]
fn get_tunnels(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<TunnelConfig>, AppError> {
    Ok(state.store.list_tunnels(&server_id)?)
}

/// Состояния туннелей сервера. Дальше о переменах сообщает событие
/// `tunnel-changed`.
#[tauri::command]
fn get_tunnel_states(
    state: State<'_, AppState>,
    server_id: String,
) -> Result<Vec<TunnelReport>, AppError> {
    Ok(tunnels::states(&state.store.list_tunnels(&server_id)?))
}

/// Проверяет и сохраняет туннель. Работающий продолжает работать с прежними
/// настройками, пока его не запустят снова.
#[tauri::command]
fn save_tunnel(state: State<'_, AppState>, input: TunnelInput) -> Result<TunnelConfig, AppError> {
    let tunnel =
        tunnels::check(&input).map_err(|failure| AppError::TunnelFailed(Box::new(failure)))?;
    state.store.save_tunnel(&tunnel)?;
    Ok(tunnel)
}

/// Останавливает туннель и удаляет его.
#[tauri::command]
fn delete_tunnel(state: State<'_, AppState>, id: String) -> Result<(), AppError> {
    tunnels::forget(&id)?;
    Ok(state.store.delete_tunnel(&id)?)
}

/// Запускает туннель; работающий запускается заново. Отвечает, когда им можно
/// пользоваться или стало ясно, что нельзя.
#[tauri::command]
fn start_tunnel(
    state: State<'_, AppState>,
    id: String,
    operation_id: Option<String>,
) -> Result<TunnelReport, AppError> {
    let tunnel = state.store.get_tunnel(&id)?;
    let operation = ssh::begin_operation(operation_id.as_deref());
    let cancelled = operation.as_ref().map(ssh::OperationHandle::cancellation);
    let result = tunnels::start(&state.store, tunnel, cancelled.as_deref());
    ssh::finish_operation(operation);
    Ok(result?)
}

/// Останавливает туннель; отвечает, когда порт свободен.
#[tauri::command]
fn stop_tunnel(id: String) -> Result<(), AppError> {
    Ok(tunnels::stop(&id)?)
}

#[tauri::command]
fn connect_server(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ServerConnection, AppError> {
    let connection = overview::connect(&state.store, &server_id, operation_id.as_deref())?;
    inventory::visits::connected(&state.store, &server_id)?;
    Ok(connection)
}

#[tauri::command]
fn replace_host_key(
    state: State<'_, AppState>,
    server_id: String,
    expected_host: String,
    expected_port: u16,
    expected_fingerprint: String,
) -> Result<(), AppError> {
    Ok(ssh::replace_host_key(
        &state.store,
        &server_id,
        &expected_host,
        expected_port,
        &expected_fingerprint,
    )?)
}

#[tauri::command]
fn accept_host_key(
    state: State<'_, AppState>,
    server_id: String,
    expected_host: String,
    expected_port: u16,
    expected_fingerprint: String,
) -> Result<(), AppError> {
    Ok(ssh::accept_host_key(
        &state.store,
        &server_id,
        &expected_host,
        expected_port,
        &expected_fingerprint,
    )?)
}

/// Обзор сервера одним ответом для экрана «Обзор».
#[tauri::command]
fn get_overview(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ServerOverview, AppError> {
    Ok(overview::overview(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Файловые системы сервера; каждая названа один раз.
#[tauri::command]
fn list_file_systems(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<Vec<FileSystem>, AppError> {
    Ok(disk::list(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Обходит папку сервера и называет самое большое в ней. Идёт минутами; отмена
/// операции останавливает обход на сервере.
#[tauri::command]
fn measure_folder(
    state: State<'_, AppState>,
    server_id: String,
    folder: String,
    expected_bytes: u64,
    operation_id: Option<String>,
) -> Result<MeasureOutcome, AppError> {
    Ok(disk::measure(
        &state.store,
        &server_id,
        &folder,
        expected_bytes,
        operation_id.as_deref(),
    )?)
}

/// Место, занятое образами, контейнерами, томами и кэшем сборки.
#[tauri::command]
fn get_container_disk_usage(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ContainerDiskUsage, AppError> {
    Ok(disk::container_usage(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Все процессы сервера. С `twice` счётчики процессора читаются дважды с паузой
/// в полсекунды: нагрузку тогда видно сразу, без следующего чтения.
#[tauri::command]
fn list_processes(
    state: State<'_, AppState>,
    server_id: String,
    twice: bool,
    operation_id: Option<String>,
) -> Result<ProcessList, AppError> {
    Ok(processes::list(
        &state.store,
        &server_id,
        twice,
        operation_id.as_deref(),
    )?)
}

/// Команда, папка и служба одного процесса.
#[tauri::command]
fn read_process(
    state: State<'_, AppState>,
    server_id: String,
    pid: u32,
    started_ticks: u64,
    operation_id: Option<String>,
) -> Result<ProcessDetails, AppError> {
    Ok(processes::read(
        &state.store,
        &server_id,
        pid,
        started_ticks,
        operation_id.as_deref(),
    )?)
}

/// Завершает процесс: просьбой TERM или, с `force`, силой KILL. Отвечает, чем
/// это кончилось.
#[tauri::command]
fn signal_process(
    state: State<'_, AppState>,
    server_id: String,
    pid: u32,
    started_ticks: u64,
    force: bool,
    access_loss_accepted: bool,
    operation_id: Option<String>,
) -> Result<SignalOutcome, AppError> {
    Ok(processes::signal(
        &state.store,
        &server_id,
        processes::Target { pid, started_ticks },
        force,
        access_loss_accepted,
        operation_id.as_deref(),
    )?)
}

/// Все службы systemd сервера с состоянием автозапуска, упавшие первыми.
/// `keep` — экземпляры шаблонов, которые показать, даже если systemd их выгрузил.
#[tauri::command]
fn list_services(
    state: State<'_, AppState>,
    server_id: String,
    keep: Vec<String>,
    operation_id: Option<String>,
) -> Result<ServiceList, AppError> {
    Ok(services::list_services(
        &state.store,
        &server_id,
        &keep,
        operation_id.as_deref(),
    )?)
}

/// Сведения об одной службе и последние строки её журнала. `whole_journal` — при
/// нужде прочитать журнал от root.
#[tauri::command]
fn read_service(
    state: State<'_, AppState>,
    server_id: String,
    service: String,
    whole_journal: bool,
    operation_id: Option<String>,
) -> Result<ServiceProfile, AppError> {
    Ok(services::read_service(
        &state.store,
        &server_id,
        &service,
        whole_journal,
        operation_id.as_deref(),
    )?)
}

/// Действие со службой от root. Возвращает её состояние после действия;
/// остановить или выключить службу, через которую подключено приложение,
/// можно только с `access_loss_accepted`.
#[tauri::command]
fn run_service_action(
    state: State<'_, AppState>,
    server_id: String,
    service: String,
    action: ServiceAction,
    access_loss_accepted: bool,
    operation_id: Option<String>,
) -> Result<ServiceProfile, AppError> {
    Ok(services::run_service_action(
        &state.store,
        &server_id,
        &service,
        action,
        access_loss_accepted,
        operation_id.as_deref(),
    )?)
}

/// Все контейнеры сервера с их состоянием.
#[tauri::command]
fn list_containers(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<Container>, AppError> {
    let operation_id = operation_id.as_deref();
    Ok(containers::lists::list_containers(
        &state.store,
        &server_id,
        operation_id,
    )?)
}

/// Нагрузка работающих контейнеров.
#[tauri::command]
fn read_container_load(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<Vec<ContainerLoad>, AppError> {
    let operation_id = operation_id.as_deref();
    Ok(containers::lists::read_load(
        &state.store,
        &server_id,
        operation_id,
    )?)
}

/// Все образы сервера.
#[tauri::command]
fn list_images(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerImage>, AppError> {
    let operation_id = operation_id.as_deref();
    Ok(containers::lists::list_images(
        &state.store,
        &server_id,
        operation_id,
    )?)
}

/// Все тома сервера.
#[tauri::command]
fn list_volumes(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerVolume>, AppError> {
    let operation_id = operation_id.as_deref();
    Ok(containers::lists::list_volumes(
        &state.store,
        &server_id,
        operation_id,
    )?)
}

/// Все сети контейнеров.
#[tauri::command]
fn list_networks(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerNetwork>, AppError> {
    let operation_id = operation_id.as_deref();
    Ok(containers::lists::list_networks(
        &state.store,
        &server_id,
        operation_id,
    )?)
}

/// Сведения о контейнере и последние строки его журнала.
#[tauri::command]
fn read_container(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    operation_id: Option<String>,
) -> Result<ContainerProfile, AppError> {
    Ok(containers::profile::read_container(
        &state.store,
        &server_id,
        &container,
        operation_id.as_deref(),
    )?)
}

/// Полное описание ресурса, со значениями переменных окружения.
#[tauri::command]
fn inspect_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<String, AppError> {
    Ok(containers::profile::inspect_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )?)
}

/// Действие с контейнером; возвращает, чем оно кончилось.
#[tauri::command]
fn run_container_action(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    action: ContainerAction,
    operation_id: Option<String>,
) -> Result<ContainerOutcome, AppError> {
    Ok(containers::actions::run_container_action(
        &state.store,
        &server_id,
        &container,
        action,
        operation_id.as_deref(),
    )?)
}

/// Создаёт и запускает контейнер; возвращает его состояние.
#[tauri::command]
fn create_container(
    state: State<'_, AppState>,
    server_id: String,
    draft: ContainerDraft,
    operation_id: Option<String>,
) -> Result<ContainerOutcome, AppError> {
    Ok(containers::create::create_container(
        &state.store,
        &server_id,
        &draft,
        operation_id.as_deref(),
    )?)
}

/// Скачивает образ.
#[tauri::command]
fn pull_image(
    state: State<'_, AppState>,
    server_id: String,
    image: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(containers::actions::pull_image(
        &state.store,
        &server_id,
        &image,
        operation_id.as_deref(),
    )?)
}

/// Создаёт том или сеть.
#[tauri::command]
fn create_container_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(containers::actions::create_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )?)
}

/// Удаляет образ, том или сеть.
#[tauri::command]
fn remove_container_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(containers::actions::remove_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )?)
}

/// Готовит терминал внутри контейнера: ищет в нём оболочку. Ничего не меняет.
#[tauri::command]
fn container_exec(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    operation_id: Option<String>,
) -> Result<ContainerExec, AppError> {
    Ok(containers::container_exec(
        &state.store,
        &server_id,
        &container,
        operation_id.as_deref(),
    )?)
}

/// Файлы журналов из `/var/log`, свежие первыми.
#[tauri::command]
fn get_log_files(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<LogFiles, AppError> {
    Ok(logs::log_files(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Начинает следить за журналом. Строки и конец приходят событиями.
#[tauri::command]
fn start_log_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    request: LogStreamRequest,
    operation_id: Option<String>,
) -> Result<LogStreamStarted, AppError> {
    let session_id = request.session_id.clone();
    Ok(log_stream::start(
        &state.store,
        &state.log_streams,
        &request,
        operation_id.as_deref(),
        move |signal| emit_log(&app, &session_id, signal),
    )?)
}

/// Передаёт строки или конец слежения интерфейсу.
fn emit_log(app: &AppHandle, session_id: &str, signal: LogSignal) {
    let session_id = session_id.to_string();
    // Окна уже может не быть: тогда сообщать некому.
    let _ = match signal {
        LogSignal::Output { text, dropped } => app.emit(
            "log-stream-output",
            LogOutput {
                session_id,
                text,
                dropped,
            },
        ),
        LogSignal::Ended(end) => app.emit("log-stream-closed", LogStreamClosed { session_id, end }),
    };
}

/// Интерфейс показал прошлые строки: можно присылать следующие.
#[tauri::command]
fn log_stream_shown(state: State<'_, AppState>, session_id: String) {
    log_stream::shown(&state.log_streams, &session_id);
}

/// Заканчивает слежение; на сервере от него ничего не остаётся.
#[tauri::command]
fn close_log_stream(state: State<'_, AppState>, session_id: String) {
    log_stream::close(&state.log_streams, &session_id);
}

/// Открытые порты и соединения сервера. Root не нужен.
#[tauri::command]
fn read_sockets(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SocketList, AppError> {
    Ok(sockets::list(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Программы открытых портов, прочитанные от root; без него — «неизвестно» с
/// причиной.
#[tauri::command]
fn read_socket_owners(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<SocketOwners, AppError> {
    Ok(sockets::owners(
        &state.store,
        &server_id,
        operation_id.as_deref(),
    )?)
}

/// Открывает текстовый файл сервера в редакторе: текст с LF, вид переводов
/// строки и SHA-256 прочитанной версии для последующего сохранения.
#[tauri::command]
fn read_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<RemoteFileContent, AppError> {
    Ok(file_editor::read_file(
        &state.store,
        &server_id,
        &path,
        operation_id.as_deref(),
    )?)
}

/// Сохраняет файл из редактора. `expected_sha256` — версия, которую читал
/// редактор (`None`, если файла не было): при расхождении возвращается
/// `Changed`, и файл на сервере остаётся нетронутым.
#[tauri::command]
fn write_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    content: String,
    line_ending: LineEnding,
    expected_sha256: Option<String>,
    operation_id: Option<String>,
) -> Result<RemoteWriteResult, AppError> {
    Ok(file_editor::write_file(
        &state.store,
        &server_id,
        &path,
        &content,
        line_ending,
        expected_sha256.as_deref(),
        operation_id.as_deref(),
    )?)
}

/// Страница папки сервера в запрошенном порядке, со счётом по всей папке.
#[tauri::command]
fn list_remote_folder(
    state: State<'_, AppState>,
    server_id: String,
    request: FolderRequest,
    operation_id: Option<String>,
) -> Result<FolderPage, AppError> {
    Ok(file_browser::list_folder(
        &state.store,
        &server_id,
        &request,
        operation_id.as_deref(),
    )?)
}

/// Создаёт папку; занятое имя — отказ, существующее не меняется.
#[tauri::command]
fn create_remote_folder(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(file_browser::create_folder(
        &state.store,
        &server_id,
        &path,
        operation_id.as_deref(),
    )?)
}

/// Создаёт пустой файл; занятое имя — отказ, существующее не меняется.
#[tauri::command]
fn create_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(file_browser::create_file(
        &state.store,
        &server_id,
        &path,
        operation_id.as_deref(),
    )?)
}

/// Меняет имя записи внутри её папки; занятое имя — отказ.
#[tauri::command]
fn rename_remote_path(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    new_name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    Ok(file_browser::rename_path(
        &state.store,
        &server_id,
        &path,
        &new_name,
        operation_id.as_deref(),
    )?)
}

/// Удаляет файлы и папки с содержимым. Необратимо; итог говорит, сколько
/// удалено и на чём действие остановилось.
#[tauri::command]
fn delete_remote_paths(
    state: State<'_, AppState>,
    server_id: String,
    paths: Vec<String>,
    operation_id: Option<String>,
) -> Result<BatchOutcome, AppError> {
    Ok(file_browser::delete_paths(
        &state.store,
        &server_id,
        &paths,
        operation_id.as_deref(),
    )?)
}

/// Меняет права, владельца и группу записей; пустое значение — «не менять».
/// Владелец меняется от root.
#[tauri::command]
fn change_remote_access(
    state: State<'_, AppState>,
    server_id: String,
    paths: Vec<String>,
    mode: String,
    owner: String,
    group: String,
    operation_id: Option<String>,
) -> Result<BatchOutcome, AppError> {
    Ok(file_browser::change_access(
        &state.store,
        &server_id,
        &paths,
        &mode,
        &owner,
        &group,
        operation_id.as_deref(),
    )?)
}

/// Отправляет интерфейсу сообщение о ходе передачи файлов. Сбой отправки не
/// прерывает передачу: итог вернёт сама команда.
fn emit_transfer_progress(app: &AppHandle, progress: &TransferProgress) {
    let _ = app.emit("transfer-progress", progress);
}

/// Загружает локальный файл или папку в каталог сервера; папка ложится в
/// подкаталог со своим именем. Без `overwrite` совпадающие файлы дают ошибку
/// `uploadConflict`, и на сервер ничего не пишется.
#[tauri::command]
fn upload_path(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    local_path: String,
    remote_path: String,
    overwrite: bool,
    operation_id: Option<String>,
) -> Result<TransferProgress, AppError> {
    Ok(file_transfer::upload_path(
        &state.store,
        &server_id,
        &local_path,
        &remote_path,
        overwrite,
        &|progress| emit_transfer_progress(&app, progress),
        operation_id.as_deref(),
    )?)
}

/// Скачивает файл или папку с сервера: `into_folder` значит, что `local_path` —
/// папка, в которой появится запись со своим именем. Существующее локальное
/// назначение не заменяется.
#[tauri::command]
fn download_path(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    remote_path: String,
    local_path: String,
    into_folder: bool,
    operation_id: Option<String>,
) -> Result<TransferProgress, AppError> {
    Ok(file_transfer::download_path(
        &state.store,
        &server_id,
        &remote_path,
        file_transfer::Destination::new(&local_path, into_folder),
        &|progress| emit_transfer_progress(&app, progress),
        operation_id.as_deref(),
    )?)
}

#[tauri::command]
fn cancel_operation(operation_id: String) -> Result<(), AppError> {
    Ok(ssh::cancel_operation(&operation_id)?)
}

#[tauri::command]
fn disconnect_server(state: State<'_, AppState>, server_id: String) -> Result<(), AppError> {
    // Явное отключение закрывает и отдельные сеансы проброса портов этого
    // профиля. Описания туннелей остаются сохранёнными, их можно запустить снова.
    tunnels::stop_server(&server_id);
    log_stream::close_server(&state.log_streams, &server_id);
    terminal::close_server(&state.terminals, &server_id);
    Ok(ssh::disconnect_server(&server_id)?)
}

/// Открывает терминал. Его вывод и конец приходят событиями `terminal-output` и
/// `terminal-closed`.
#[tauri::command]
fn start_terminal(
    app: AppHandle,
    state: State<'_, AppState>,
    request: TerminalRequest,
    operation_id: Option<String>,
) -> Result<TerminalStarted, AppError> {
    let session_id = request.session_id.clone();
    Ok(terminal::start(
        &state.store,
        &state.terminals,
        &request,
        operation_id.as_deref(),
        move |signal| emit_terminal(&app, &session_id, signal),
    )?)
}

/// Передаёт интерфейсу вывод или конец терминала.
fn emit_terminal(app: &AppHandle, session_id: &str, signal: TerminalSignal) {
    let session_id = session_id.to_string();
    // Окна, которому отправлять, может уже не быть.
    let _ = match signal {
        TerminalSignal::Output { data, size } => app.emit(
            "terminal-output",
            TerminalOutput {
                session_id,
                data,
                size,
            },
        ),
        TerminalSignal::Ended(end) => {
            app.emit("terminal-closed", TerminalClosed { session_id, end })
        }
    };
}

/// Отправляет ввод программе в терминале.
#[tauri::command]
fn terminal_input(
    state: State<'_, AppState>,
    session_id: String,
    data: String,
) -> Result<(), AppError> {
    Ok(terminal::input(&state.terminals, &session_id, data)?)
}

/// Сообщает программе в терминале новый размер экрана.
#[tauri::command]
fn terminal_resize(state: State<'_, AppState>, request: TerminalResize) -> Result<(), AppError> {
    Ok(terminal::resize(&state.terminals, &request)?)
}

/// Интерфейс показал столько байт вывода: терминал может читать дальше.
#[tauri::command]
fn terminal_seen(state: State<'_, AppState>, session_id: String, size: usize) {
    terminal::seen(&state.terminals, &session_id, size);
}

/// Что сейчас работает в терминале. Отвечает не позже чем через две секунды.
#[tauri::command]
fn get_terminal_job(state: State<'_, AppState>, session_id: String) -> TerminalJob {
    terminal::job(&state.terminals, &session_id)
}

/// Закрывает терминал вместе с тем, что в нём работает.
#[tauri::command]
fn close_terminal(state: State<'_, AppState>, session_id: String) {
    terminal::close(&state.terminals, &session_id);
}

/// Идентификатор пункта меню «Завершить».
#[cfg(target_os = "macos")]
const QUIT_MENU_ITEM: &str = "quit";

/// Пункт меню «Завершить»: интерфейс подписывает его на своём языке.
#[cfg(target_os = "macos")]
struct QuitMenuItem(tauri::menu::MenuItem<tauri::Wry>);

/// Ставит меню приложения на macOS. Оно повторяет стандартное, кроме пункта
/// «Завершить»: стандартный завершает программу сразу, не спрашивая окно, и
/// действие, которое идёт на сервере, обрывалось бы без предупреждения. Свой
/// пункт просит окно закрыться, и интерфейс успевает задать вопрос. Завершение
/// из Dock и при выходе из системы по-прежнему вопроса не задаёт.
#[cfg(target_os = "macos")]
fn install_app_menu(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

    let handle = app.handle();
    let name = handle.package_info().name.clone();
    let quit = MenuItem::with_id(
        handle,
        QUIT_MENU_ITEM,
        format!("Quit {name}"),
        true,
        Some("CmdOrCtrl+Q"),
    )?;
    let application = Submenu::with_items(
        handle,
        &name,
        true,
        &[
            &PredefinedMenuItem::about(handle, None, None)?,
            &PredefinedMenuItem::separator(handle)?,
            &PredefinedMenuItem::services(handle, None)?,
            &PredefinedMenuItem::separator(handle)?,
            &PredefinedMenuItem::hide(handle, None)?,
            &PredefinedMenuItem::hide_others(handle, None)?,
            &PredefinedMenuItem::show_all(handle, None)?,
            &PredefinedMenuItem::separator(handle)?,
            &quit,
        ],
    )?;
    // Без меню правки в окне не работают Cmd+C, Cmd+V и Cmd+Z.
    let edit = Submenu::with_items(
        handle,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(handle, None)?,
            &PredefinedMenuItem::redo(handle, None)?,
            &PredefinedMenuItem::separator(handle)?,
            &PredefinedMenuItem::cut(handle, None)?,
            &PredefinedMenuItem::copy(handle, None)?,
            &PredefinedMenuItem::paste(handle, None)?,
            &PredefinedMenuItem::select_all(handle, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        handle,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(handle, None)?,
            &PredefinedMenuItem::maximize(handle, None)?,
            &PredefinedMenuItem::fullscreen(handle, None)?,
            &PredefinedMenuItem::separator(handle)?,
            &PredefinedMenuItem::close_window(handle, None)?,
        ],
    )?;
    app.set_menu(Menu::with_items(handle, &[&application, &edit, &window])?)?;
    app.manage(QuitMenuItem(quit));
    app.on_menu_event(|app, event| {
        if event.id().as_ref() != QUIT_MENU_ITEM {
            return;
        }
        match app.get_webview_window("main") {
            // Окно получает обычный запрос закрытия и может отказать.
            Some(window) => {
                let _ = window.close();
            }
            None => app.exit(0),
        }
    });
    Ok(())
}

/// Сколько ждать, пока интерфейс отзовётся на просьбу системы завершиться.
#[cfg(target_os = "macos")]
const QUIT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Показывает окно и просит его закрыться: вопрос задаст интерфейс. Если он не
/// отзывается, приложение завершается без вопроса.
#[cfg(target_os = "macos")]
fn ask_before_quit(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        app.exit(0);
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = window.close();
    let (app, asked) = (app.clone(), quit_request::number());
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_PATIENCE);
        let _ = app.run_on_main_thread(move || quit_request::give_up(asked));
    });
}

/// Интерфейс узнал о просьбе закрыться и ответит на неё сам. `true` — закрыться
/// велит система: выход из неё, перезагрузка или выключение. Различает это только
/// macOS.
#[tauri::command]
fn note_quit_question() -> bool {
    #[cfg(target_os = "macos")]
    let by_system = quit_request::heard();
    #[cfg(not(target_os = "macos"))]
    let by_system = false;
    by_system
}

/// Говорит системе, что приложение пока не завершается: пользователь отказался
/// или ещё думает над вопросом, который задал себе сам. Если она ни о чём не
/// просила, команда ничего не делает. Согласие отдельной команды не требует: о нём
/// говорит закрытое окно.
#[tauri::command]
fn refuse_quit(app: AppHandle) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    app.run_on_main_thread(|| quit_request::answer(false))
        .map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = app;
    Ok(())
}

/// Подписывает пункт меню «Завершить» на языке интерфейса. Меню приложения
/// есть только в macOS; в остальных системах команда ничего не делает.
#[tauri::command]
fn set_quit_label(app: AppHandle, label: String) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    if let Some(item) = app.try_state::<QuitMenuItem>() {
        item.0.set_text(label).map_err(|error| error.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, label);
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let data_dir = app.path().app_local_data_dir()?;
            // Окно открывается и без данных: в нём интерфейс объясняет, что
            // случилось. Остальные команды он в этом случае не вызывает.
            let startup_error = match AppState::open(&data_dir) {
                Ok(state) => {
                    workspace::watch_vault(&state.store);
                    app.manage(state);
                    None
                }
                Err(error) => Some(error),
            };
            app.manage(StartupStatus(startup_error));
            let window = app.handle().clone();
            tunnels::on_change(move |report| {
                let _ = window.emit("tunnel-changed", report);
            });
            #[cfg(target_os = "macos")]
            {
                install_app_menu(app)?;
                let handle = app.handle().clone();
                let installed = quit_request::install(move || ask_before_quit(&handle));
                if !installed {
                    eprintln!("The system will not ask before it ends the app");
                }
            }
            if let Some(window) = app.get_webview_window("main") {
                window_place::place(&window);
                window.show()?;
            }
            Ok(())
        })
        .on_window_event(|_window, _event| {
            #[cfg(target_os = "macos")]
            if matches!(_event, tauri::WindowEvent::Destroyed) {
                quit_request::answer(true);
            }
        })
        .invoke_handler(command_guard::guarded(tauri::generate_handler![
            get_startup_error,
            set_quit_label,
            refuse_quit,
            note_quit_question,
            get_workspace,
            save_workspace,
            get_settings,
            save_settings,
            get_credential_status,
            unlock_credentials,
            lock_credentials,
            note_use,
            change_master_password,
            reset_credentials,
            list_servers,
            read_ssh_sources,
            inspect_private_key,
            list_agent_keys,
            get_saved_secrets,
            get_server_change_effect,
            get_server_delete_effect,
            save_server,
            delete_server,
            export_server_list,
            check_server_list,
            preview_server_list,
            import_server_list,
            cancel_operation,
            disconnect_server,
            connect_server,
            replace_host_key,
            accept_host_key,
            get_overview,
            list_file_systems,
            measure_folder,
            get_container_disk_usage,
            list_processes,
            read_process,
            signal_process,
            list_services,
            read_service,
            run_service_action,
            list_cron_jobs,
            forecast_cron_schedule,
            save_cron_job,
            run_cron_action,
            read_packages,
            search_packages,
            read_package,
            plan_package_change,
            run_package_change,
            check_package_change,
            refresh_package_lists,
            read_accounts,
            read_account_logins,
            check_new_account,
            create_account,
            plan_account_removal,
            remove_account,
            set_account_lock,
            set_account_password,
            set_account_shell,
            change_account_groups,
            create_account_group,
            delete_account_group,
            list_compose_projects,
            find_compose_files,
            read_compose_project,
            run_compose_action,
            read_firewall,
            check_firewall_rule,
            add_firewall_rule,
            remove_firewall_rule,
            enable_firewall,
            disable_firewall,
            firewall_enable_plan,
            list_authorized_keys,
            read_key_settings,
            inspect_public_key,
            add_authorized_key,
            remove_authorized_key,
            get_security_state,
            read_problem_signals,
            get_hidden_problems,
            set_hidden_problem,
            get_server_summaries,
            save_server_summary,
            get_inventory,
            read_inventory_part,
            get_server_visits,
            plan_visits,
            visit_server,
            get_outdated_programs,
            set_auto_updates,
            get_power_state,
            check_access_after_reboot,
            change_power,
            cancel_power,
            probe_boot,
            get_cleanup_sizes,
            run_cleanup,
            get_saved_commands,
            save_saved_command,
            delete_saved_command,
            run_saved_command,
            get_terminal_command,
            get_tunnels,
            save_tunnel,
            delete_tunnel,
            get_tunnel_states,
            start_tunnel,
            stop_tunnel,
            list_containers,
            read_container_load,
            list_images,
            list_volumes,
            list_networks,
            read_container,
            inspect_resource,
            run_container_action,
            create_container,
            pull_image,
            create_container_resource,
            remove_container_resource,
            container_exec,
            get_log_files,
            start_log_stream,
            log_stream_shown,
            close_log_stream,
            read_sockets,
            read_socket_owners,
            read_remote_file,
            write_remote_file,
            list_remote_folder,
            create_remote_folder,
            create_remote_file,
            rename_remote_path,
            delete_remote_paths,
            change_remote_access,
            upload_path,
            download_path,
            start_terminal,
            terminal_input,
            terminal_resize,
            terminal_seen,
            get_terminal_job,
            close_terminal
        ]))
        .run(tauri::generate_context!())
        .expect("error while running servmgrbox application");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ в действии с файлом доходит до интерфейса вариантом с причиной,
    /// а пометка в середине чужого текста остаётся обычной ошибкой.
    #[test]
    fn a_file_failure_reaches_the_interface_with_its_reason() {
        use file_failure::{FileFailure, FileReason};
        let failure = FileFailure::new(
            FileReason::Exists,
            &server_path::ServerPath::new("/srv/a b"),
        );
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(sent["kind"], "fileFailed");
        assert_eq!(sent["reason"], "exists");
        assert_eq!(sent["path"], "/srv/a b");
        let inside = format!(
            "ls: FILE_FAILED:{}",
            r#"{"reason":"exists","path":"/","detail":""}"#
        );
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ в действии со службой доходит до интерфейса причиной, а не текстом.
    #[test]
    fn a_service_failure_reaches_the_interface_with_its_reason() {
        use services::{ServiceFailure, ServiceReason};
        let failure = ServiceFailure::new(ServiceReason::AccessUnit, "ssh.service");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(sent["kind"], "serviceFailed");
        assert_eq!(sent["reason"], "accessUnit");
        assert_eq!(sent["unit"], "ssh.service");
        let inside = format!(
            "systemctl: SERVICE_FAILED:{}",
            r#"{"reason":"notFound","unit":"x.service","detail":"","profile":null}"#
        );
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ в действии с контейнером доходит до интерфейса причиной, а не
    /// текстом.
    #[test]
    fn a_container_failure_reaches_the_interface_with_its_reason() {
        use container_failure::{ContainerFailure, ContainerReason};
        let failure = ContainerFailure::new(ContainerReason::NameTaken, "web");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(sent["kind"], "containerFailed");
        assert_eq!(sent["reason"], "nameTaken");
        assert_eq!(sent["target"], "web");
        let inside = format!(
            "docker: CONTAINER_FAILED:{}",
            r#"{"reason":"notFound","target":"x","detail":"","container":null}"#
        );
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ в действии с проектом Compose доходит до интерфейса причиной.
    #[test]
    fn a_compose_failure_reaches_the_interface_with_its_reason() {
        use compose_failure::{ComposeFailure, ComposeReason};
        let failure = ComposeFailure::new(ComposeReason::Changed, "shop");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(sent["kind"], "composeFailed");
        assert_eq!(sent["reason"], "changed");
        assert_eq!(sent["target"], "shop");
        let inside = "build: COMPOSE_FAILED:{}".to_string();
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ файрвола приходит интерфейсу с причиной и ответом сервера.
    #[test]
    fn a_firewall_refusal_is_typed() {
        use firewall_failure::{FirewallFailure, FirewallReason};
        let failure = FirewallFailure::about(FirewallReason::Rejected, "8080", "ERROR: Bad port");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "kind": "firewallFailed",
                "reason": "rejected",
                "target": "8080",
                "detail": "ERROR: Bad port"
            })
        );
        let inside = "ufw: FIREWALL_FAILED:{}".to_string();
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ в действии с учётной записью приходит с причиной и целью.
    #[test]
    fn an_account_refusal_is_typed() {
        use account_failure::{AccountFailure, AccountReason};
        let failure = AccountFailure::about(AccountReason::PrimaryGroup, "ann,bob", "");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "kind": "accountFailed",
                "reason": "primaryGroup",
                "target": "ann,bob",
                "detail": ""
            })
        );
        let inside = "useradd: ACCOUNT_FAILED:{}".to_string();
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ менять пакеты приходит с причиной и именами.
    #[test]
    fn a_package_refusal_is_typed() {
        use package_failure::{PackageFailure, PackageReason};
        let failure = PackageFailure::of(PackageReason::Protected, "openssh-server");
        let sent = serde_json::to_value(AppError::from(failure.into_error())).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "kind": "packageFailed",
                "reason": "protected",
                "names": ["openssh-server"],
                "detail": ""
            })
        );
        let inside = "E: PACKAGE_FAILED:{}".to_string();
        assert!(matches!(AppError::from(inside), AppError::Message { .. }));
    }

    /// Отказ cron приходит интерфейсу с причиной, полем и советом.
    #[test]
    fn a_cron_refusal_is_typed() {
        use cron_schedule::{CronKind, CronTiming};
        let error = CronTiming::parse("5/15 * * * *", CronKind::Debian).unwrap_err();
        let error = cron_failure::CronFailure::from(error).into_error();
        let sent = serde_json::to_value(AppError::from(error)).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "kind": "cronFailed",
                "reason": "field",
                "target": "5/15",
                "detail": "",
                "field": "minute",
                "hint": { "kind": "stepNeedsRange", "suggestion": "5-59/15" }
            })
        );
    }

    /// Отменой считается только сообщение, целиком равное служебному тексту
    /// отмены. Текст, где те же слова пришли с сервера внутри другой ошибки,
    /// остаётся обычной ошибкой и будет показан пользователю.
    #[test]
    fn only_the_exact_cancellation_message_becomes_the_cancelled_kind() {
        assert!(matches!(
            AppError::from(ssh::OPERATION_CANCELLED.to_string()),
            AppError::Cancelled { .. }
        ));
        for text in [
            "The server said: Operation cancelled",
            "Operation cancelled by quota daemon",
            "operation cancelled",
        ] {
            assert!(
                matches!(AppError::from(text.to_string()), AppError::Message { .. }),
                "{text}"
            );
        }
    }

    /// Сбой подключения доходит до интерфейса отдельным видом ошибки со своим
    /// шагом; пометка не в начале текста и испорченная пометка — обычный текст.
    #[test]
    fn a_failed_connection_reaches_the_interface_with_its_step() {
        let payload = serde_json::json!({
            "step": "authentication", "server": "gate", "host": "10.0.0.1", "port": 22,
            "detail": "HOST_KEY_UNKNOWN:{}", "target": "web", "message": "rejected",
        });
        let sent =
            serde_json::to_value(AppError::from(format!("CONNECTION_FAILED:{payload}"))).unwrap();
        assert_eq!(sent["kind"], "connectionFailed");
        for (field, value) in payload.as_object().unwrap() {
            assert_eq!(&sent[field], value, "{field}");
        }
        for text in [
            format!("The server said: CONNECTION_FAILED:{payload}"),
            "CONNECTION_FAILED:{\"step\":\"invented\"}".to_string(),
            "CONNECTION_FAILED:".to_string(),
        ] {
            assert!(
                matches!(AppError::from(text.clone()), AppError::Message { .. }),
                "{text}"
            );
        }
    }
}
