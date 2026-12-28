//! Готовые очистки.

use crate::cleanup::{CleanupJob, CleanupOutcome, CleanupSizes};
use crate::server_call::ServerCall;
use crate::{cleanup, AppError};

/// Сколько места могут освободить готовые очистки.
#[tauri::command]
pub(crate) fn get_cleanup_sizes(call: ServerCall) -> Result<CleanupSizes, AppError> {
    cleanup::sizes(&call)
}

/// Выполняет готовую очистку и измеряет, что она освободила.
#[tauri::command]
pub(crate) fn run_cleanup(call: ServerCall, job: CleanupJob) -> Result<CleanupOutcome, AppError> {
    cleanup::run(&call, &job)
}
