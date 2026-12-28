//! Контейнеры, образы, тома и сети.

use crate::container_items::Container;
use crate::containers::{
    ContainerAction, ContainerDraft, ContainerExec, ContainerImage, ContainerLoad,
    ContainerNetwork, ContainerOutcome, ContainerProfile, ContainerVolume, ResourceKind,
    ResourceList,
};
use crate::server_call::ServerCall;
use crate::{containers, AppError};

/// Все контейнеры сервера с их состоянием.
#[tauri::command]
pub(crate) fn list_containers(call: ServerCall) -> Result<ResourceList<Container>, AppError> {
    containers::lists::list_containers(&call)
}

/// Нагрузка работающих контейнеров.
#[tauri::command]
pub(crate) fn read_container_load(call: ServerCall) -> Result<Vec<ContainerLoad>, AppError> {
    containers::lists::read_load(&call)
}

/// Все образы сервера.
#[tauri::command]
pub(crate) fn list_images(call: ServerCall) -> Result<ResourceList<ContainerImage>, AppError> {
    containers::lists::list_images(&call)
}

/// Все тома сервера.
#[tauri::command]
pub(crate) fn list_volumes(call: ServerCall) -> Result<ResourceList<ContainerVolume>, AppError> {
    containers::lists::list_volumes(&call)
}

/// Все сети контейнеров.
#[tauri::command]
pub(crate) fn list_networks(call: ServerCall) -> Result<ResourceList<ContainerNetwork>, AppError> {
    containers::lists::list_networks(&call)
}

/// Сведения о контейнере и последние строки его журнала.
#[tauri::command]
pub(crate) fn read_container(
    call: ServerCall,
    container: String,
) -> Result<ContainerProfile, AppError> {
    containers::profile::read_container(&call, &container)
}

/// Полное описание ресурса, со значениями переменных окружения.
#[tauri::command]
pub(crate) fn inspect_resource(
    call: ServerCall,
    kind: ResourceKind,
    name: String,
) -> Result<String, AppError> {
    containers::profile::inspect_resource(&call, kind, &name)
}

/// Действие с контейнером; возвращает, чем оно кончилось.
#[tauri::command]
pub(crate) fn run_container_action(
    call: ServerCall,
    container: String,
    action: ContainerAction,
) -> Result<ContainerOutcome, AppError> {
    containers::actions::run_container_action(&call, &container, action)
}

/// Создаёт и запускает контейнер; возвращает его состояние.
#[tauri::command]
pub(crate) fn create_container(
    call: ServerCall,
    draft: ContainerDraft,
) -> Result<ContainerOutcome, AppError> {
    containers::create::create_container(&call, &draft)
}

/// Скачивает образ.
#[tauri::command]
pub(crate) fn pull_image(call: ServerCall, image: String) -> Result<(), AppError> {
    containers::actions::pull_image(&call, &image)
}

/// Создаёт том или сеть.
#[tauri::command]
pub(crate) fn create_container_resource(
    call: ServerCall,
    kind: ResourceKind,
    name: String,
) -> Result<(), AppError> {
    containers::actions::create_resource(&call, kind, &name)
}

/// Удаляет образ, том или сеть.
#[tauri::command]
pub(crate) fn remove_container_resource(
    call: ServerCall,
    kind: ResourceKind,
    name: String,
) -> Result<(), AppError> {
    containers::actions::remove_resource(&call, kind, &name)
}

/// Готовит терминал внутри контейнера: ищет в нём оболочку. Ничего не меняет.
#[tauri::command]
pub(crate) fn container_exec(
    call: ServerCall,
    container: String,
) -> Result<ContainerExec, AppError> {
    containers::container_exec(&call, &container)
}
