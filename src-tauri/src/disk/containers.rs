//! Место, занятое образами, контейнерами, томами и кэшем сборки.

use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::container_runtime::find;
use crate::container_usage;
use crate::disk::ContainerDiskUsage;
use crate::server_call::ServerCall;
use crate::ssh::with_long_work_client;
use crate::AppError;

/// Спрашивает программу контейнеров по второму соединению: на большом сервере
/// это долго.
pub(crate) fn usage(call: &ServerCall) -> Result<ContainerDiskUsage, AppError> {
    with_long_work_client(call, |client, profile| {
        let refuse = |reason, detail| {
            AppError::from(ContainerFailure {
                detail,
                ..ContainerFailure::new(reason, "")
            })
        };
        let runtime =
            find(client)?.map_err(|detail| refuse(ContainerReason::Unavailable, detail))?;
        let kinds = container_usage::read(client, profile, &call.store, &runtime)?
            .map_err(|detail| refuse(ContainerReason::Failed, detail))?;
        Ok(ContainerDiskUsage {
            program: runtime.program,
            kinds,
        })
    })
}
