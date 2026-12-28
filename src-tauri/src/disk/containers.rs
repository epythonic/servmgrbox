//! Место, занятое образами, контейнерами, томами и кэшем сборки.

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_runtime::find;
use crate::container_usage;
use crate::models::ContainerDiskUsage;
use crate::ssh::with_long_work_client;
use crate::storage::Store;
use crate::AppError;

/// Спрашивает программу контейнеров по второму соединению: на большом сервере
/// это долго.
pub(crate) fn usage(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<ContainerDiskUsage, AppError> {
    with_long_work_client(store, server_id, operation_id, |client, profile| {
        let refuse = |reason, detail| {
            AppError::from(ContainerFailure {
                detail,
                ..ContainerFailure::new(reason, "")
            })
        };
        let runtime =
            find(client)?.map_err(|detail| refuse(ContainerReason::Unavailable, detail))?;
        let kinds = container_usage::read(client, profile, store, &runtime)?
            .map_err(|detail| refuse(ContainerReason::Failed, detail))?;
        Ok(ContainerDiskUsage {
            program: runtime.program,
            kinds,
        })
    })
}
