//! Контейнеры, образы, тома и сети.

use crate::app_state::AppState;
use crate::container_items::Container;
use crate::containers::{
    ContainerAction, ContainerDraft, ContainerExec, ContainerImage, ContainerLoad,
    ContainerNetwork, ContainerOutcome, ContainerProfile, ContainerVolume, ResourceKind,
    ResourceList,
};
use crate::{containers, AppError};
use tauri::State;

/// Все контейнеры сервера с их состоянием.
#[tauri::command]
pub(crate) fn list_containers(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<Container>, AppError> {
    let operation_id = operation_id.as_deref();
    containers::lists::list_containers(&state.store, &server_id, operation_id)
}

/// Нагрузка работающих контейнеров.
#[tauri::command]
pub(crate) fn read_container_load(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<Vec<ContainerLoad>, AppError> {
    let operation_id = operation_id.as_deref();
    containers::lists::read_load(&state.store, &server_id, operation_id)
}

/// Все образы сервера.
#[tauri::command]
pub(crate) fn list_images(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerImage>, AppError> {
    let operation_id = operation_id.as_deref();
    containers::lists::list_images(&state.store, &server_id, operation_id)
}

/// Все тома сервера.
#[tauri::command]
pub(crate) fn list_volumes(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerVolume>, AppError> {
    let operation_id = operation_id.as_deref();
    containers::lists::list_volumes(&state.store, &server_id, operation_id)
}

/// Все сети контейнеров.
#[tauri::command]
pub(crate) fn list_networks(
    state: State<'_, AppState>,
    server_id: String,
    operation_id: Option<String>,
) -> Result<ResourceList<ContainerNetwork>, AppError> {
    let operation_id = operation_id.as_deref();
    containers::lists::list_networks(&state.store, &server_id, operation_id)
}

/// Сведения о контейнере и последние строки его журнала.
#[tauri::command]
pub(crate) fn read_container(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    operation_id: Option<String>,
) -> Result<ContainerProfile, AppError> {
    containers::profile::read_container(
        &state.store,
        &server_id,
        &container,
        operation_id.as_deref(),
    )
}

/// Полное описание ресурса, со значениями переменных окружения.
#[tauri::command]
pub(crate) fn inspect_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<String, AppError> {
    containers::profile::inspect_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )
}

/// Действие с контейнером; возвращает, чем оно кончилось.
#[tauri::command]
pub(crate) fn run_container_action(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    action: ContainerAction,
    operation_id: Option<String>,
) -> Result<ContainerOutcome, AppError> {
    containers::actions::run_container_action(
        &state.store,
        &server_id,
        &container,
        action,
        operation_id.as_deref(),
    )
}

/// Создаёт и запускает контейнер; возвращает его состояние.
#[tauri::command]
pub(crate) fn create_container(
    state: State<'_, AppState>,
    server_id: String,
    draft: ContainerDraft,
    operation_id: Option<String>,
) -> Result<ContainerOutcome, AppError> {
    containers::create::create_container(&state.store, &server_id, &draft, operation_id.as_deref())
}

/// Скачивает образ.
#[tauri::command]
pub(crate) fn pull_image(
    state: State<'_, AppState>,
    server_id: String,
    image: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    containers::actions::pull_image(&state.store, &server_id, &image, operation_id.as_deref())
}

/// Создаёт том или сеть.
#[tauri::command]
pub(crate) fn create_container_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    containers::actions::create_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )
}

/// Удаляет образ, том или сеть.
#[tauri::command]
pub(crate) fn remove_container_resource(
    state: State<'_, AppState>,
    server_id: String,
    kind: ResourceKind,
    name: String,
    operation_id: Option<String>,
) -> Result<(), AppError> {
    containers::actions::remove_resource(
        &state.store,
        &server_id,
        kind,
        &name,
        operation_id.as_deref(),
    )
}

/// Готовит терминал внутри контейнера: ищет в нём оболочку. Ничего не меняет.
#[tauri::command]
pub(crate) fn container_exec(
    state: State<'_, AppState>,
    server_id: String,
    container: String,
    operation_id: Option<String>,
) -> Result<ContainerExec, AppError> {
    containers::container_exec(
        &state.store,
        &server_id,
        &container,
        operation_id.as_deref(),
    )
}
