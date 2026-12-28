//! Файлы на сервере: список, редактор, передача.

use crate::app_state::AppState;
use crate::file_browser::{BatchOutcome, FolderPage, FolderRequest};
use crate::file_editor::{LineEnding, RemoteFileContent, RemoteWriteResult};
use crate::file_transfer::TransferProgress;
use crate::{file_browser, file_editor, file_transfer, AppError};
use tauri::{AppHandle, Emitter, State};

/// Открывает текстовый файл сервера в редакторе: текст с LF, вид переводов
/// строки и SHA-256 прочитанной версии для последующего сохранения.
#[tauri::command]
pub(crate) fn read_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<RemoteFileContent, AppError> {
    file_editor::read_file(&state.store, &server_id, &path, operation_id.as_deref())
}

/// Сохраняет файл из редактора. `expected_sha256` — версия, которую читал
/// редактор (`None`, если файла не было): при расхождении возвращается
/// `Changed`, и файл на сервере остаётся нетронутым.
#[tauri::command]
pub(crate) fn write_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    content: String,
    line_ending: LineEnding,
    expected_sha256: Option<String>,
    operation_id: Option<String>,
) -> Result<RemoteWriteResult, AppError> {
    file_editor::write_file(
        &state.store,
        &server_id,
        &path,
        &content,
        line_ending,
        expected_sha256.as_deref(),
        operation_id.as_deref(),
    )
}

/// Страница папки сервера в запрошенном порядке, со счётом по всей папке.
#[tauri::command]
pub(crate) fn list_remote_folder(
    state: State<'_, AppState>,
    server_id: String,
    request: FolderRequest,
    operation_id: Option<String>,
) -> Result<FolderPage, AppError> {
    file_browser::list_folder(&state.store, &server_id, &request, operation_id.as_deref())
}

/// Создаёт папку; занятое имя — отказ, существующее не меняется.
#[tauri::command]
pub(crate) fn create_remote_folder(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    file_browser::create_folder(&state.store, &server_id, &path, operation_id.as_deref())
}

/// Создаёт пустой файл; занятое имя — отказ, существующее не меняется.
#[tauri::command]
pub(crate) fn create_remote_file(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    file_browser::create_file(&state.store, &server_id, &path, operation_id.as_deref())
}

/// Меняет имя записи внутри её папки; занятое имя — отказ.
#[tauri::command]
pub(crate) fn rename_remote_path(
    state: State<'_, AppState>,
    server_id: String,
    path: String,
    new_name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    file_browser::rename_path(
        &state.store,
        &server_id,
        &path,
        &new_name,
        operation_id.as_deref(),
    )
}

/// Удаляет файлы и папки с содержимым. Необратимо; итог говорит, сколько
/// удалено и на чём действие остановилось.
#[tauri::command]
pub(crate) fn delete_remote_paths(
    state: State<'_, AppState>,
    server_id: String,
    paths: Vec<String>,
    operation_id: Option<String>,
) -> Result<BatchOutcome, AppError> {
    file_browser::delete_paths(&state.store, &server_id, &paths, operation_id.as_deref())
}

/// Меняет права, владельца и группу записей; пустое значение — «не менять».
/// Владелец меняется от root.
#[tauri::command]
pub(crate) fn change_remote_access(
    state: State<'_, AppState>,
    server_id: String,
    paths: Vec<String>,
    mode: String,
    owner: String,
    group: String,
    operation_id: Option<String>,
) -> Result<BatchOutcome, AppError> {
    file_browser::change_access(
        &state.store,
        &server_id,
        &paths,
        &mode,
        &owner,
        &group,
        operation_id.as_deref(),
    )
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
pub(crate) fn upload_path(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    local_path: String,
    remote_path: String,
    overwrite: bool,
    operation_id: Option<String>,
) -> Result<TransferProgress, AppError> {
    file_transfer::upload_path(
        &state.store,
        &server_id,
        &local_path,
        &remote_path,
        overwrite,
        &|progress| emit_transfer_progress(&app, progress),
        operation_id.as_deref(),
    )
}

/// Скачивает файл или папку с сервера: `into_folder` значит, что `local_path` —
/// папка, в которой появится запись со своим именем. Существующее локальное
/// назначение не заменяется.
#[tauri::command]
pub(crate) fn download_path(
    app: AppHandle,
    state: State<'_, AppState>,
    server_id: String,
    remote_path: String,
    local_path: String,
    into_folder: bool,
    operation_id: Option<String>,
) -> Result<TransferProgress, AppError> {
    file_transfer::download_path(
        &state.store,
        &server_id,
        &remote_path,
        file_transfer::Destination::new(&local_path, into_folder),
        &|progress| emit_transfer_progress(&app, progress),
        operation_id.as_deref(),
    )
}
