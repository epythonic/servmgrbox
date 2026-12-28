//! Файлы на сервере: список, редактор, передача.

use crate::file_browser::{BatchOutcome, FolderPage, FolderRequest};
use crate::file_editor::{LineEnding, RemoteFileContent, RemoteWriteResult};
use crate::file_transfer::TransferProgress;
use crate::server_call::ServerCall;
use crate::{file_browser, file_editor, file_transfer, AppError};
use tauri::{AppHandle, Emitter};

/// Открывает текстовый файл сервера в редакторе: текст с LF, вид переводов
/// строки и SHA-256 прочитанной версии для последующего сохранения.
#[tauri::command]
pub(crate) fn read_remote_file(
    call: ServerCall,
    path: String,
) -> Result<RemoteFileContent, AppError> {
    file_editor::read_file(&call, &path)
}

/// Сохраняет файл из редактора. `expected_sha256` — версия, которую читал
/// редактор (`None`, если файла не было): при расхождении возвращается
/// `Changed`, и файл на сервере остаётся нетронутым.
#[tauri::command]
pub(crate) fn write_remote_file(
    call: ServerCall,
    path: String,
    content: String,
    line_ending: LineEnding,
    expected_sha256: Option<String>,
) -> Result<RemoteWriteResult, AppError> {
    file_editor::write_file(
        &call,
        &path,
        &content,
        line_ending,
        expected_sha256.as_deref(),
    )
}

/// Страница папки сервера в запрошенном порядке, со счётом по всей папке.
#[tauri::command]
pub(crate) fn list_remote_folder(
    call: ServerCall,
    request: FolderRequest,
) -> Result<FolderPage, AppError> {
    file_browser::list_folder(&call, &request)
}

/// Создаёт папку; занятое имя — отказ, существующее не меняется.
#[tauri::command]
pub(crate) fn create_remote_folder(call: ServerCall, path: String) -> Result<(), AppError> {
    file_browser::create_folder(&call, &path)
}

/// Создаёт пустой файл; занятое имя — отказ, существующее не меняется.
#[tauri::command]
pub(crate) fn create_remote_file(call: ServerCall, path: String) -> Result<(), AppError> {
    file_browser::create_file(&call, &path)
}

/// Меняет имя записи внутри её папки; занятое имя — отказ.
#[tauri::command]
pub(crate) fn rename_remote_path(
    call: ServerCall,
    path: String,
    new_name: String,
) -> Result<(), AppError> {
    file_browser::rename_path(&call, &path, &new_name)
}

/// Удаляет файлы и папки с содержимым. Необратимо; итог говорит, сколько
/// удалено и на чём действие остановилось.
#[tauri::command]
pub(crate) fn delete_remote_paths(
    call: ServerCall,
    paths: Vec<String>,
) -> Result<BatchOutcome, AppError> {
    file_browser::delete_paths(&call, &paths)
}

/// Меняет права, владельца и группу записей; пустое значение — «не менять».
/// Владелец меняется от root.
#[tauri::command]
pub(crate) fn change_remote_access(
    call: ServerCall,
    paths: Vec<String>,
    mode: String,
    owner: String,
    group: String,
) -> Result<BatchOutcome, AppError> {
    file_browser::change_access(&call, &paths, &mode, &owner, &group)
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
    call: ServerCall,
    local_path: String,
    remote_path: String,
    overwrite: bool,
) -> Result<(), AppError> {
    file_transfer::upload_path(&call, &local_path, &remote_path, overwrite, &|progress| {
        emit_transfer_progress(&app, progress)
    })
}

/// Скачивает файл или папку с сервера: `into_folder` значит, что `local_path` —
/// папка, в которой появится запись со своим именем. Существующее локальное
/// назначение не заменяется.
#[tauri::command]
pub(crate) fn download_path(
    app: AppHandle,
    call: ServerCall,
    remote_path: String,
    local_path: String,
    into_folder: bool,
) -> Result<(), AppError> {
    file_transfer::download_path(
        &call,
        &remote_path,
        &file_transfer::Destination::new(&local_path, into_folder),
        &|progress| emit_transfer_progress(&app, progress),
    )
}
