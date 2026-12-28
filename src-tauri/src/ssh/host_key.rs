//! Ключ сервера: какой попросить, верен ли показанный и что записать, когда
//! пользователь его принял.

use super::connect::{bastions_of, Attempt};
use super::operations::Cancellation;
use crate::app_error::{ChangedHostKey, UnknownHostKey};
use crate::dial::Entry;
use crate::known_hosts::{fingerprint, KnownHosts, Verdict};
use crate::models::ServerProfile;
use crate::storage::Store;
use crate::AppError;
use ssh2::{HostKeyType, MethodType, Session};

/// Слова об отозванном ключе сервера. По ним же подключение не повторяют:
/// отозванный ключ вторая попытка не исправит.
pub(super) const REVOKED: &str = "is marked as revoked in ~/.ssh/known_hosts";

/// Просит у сервера ключ того типа, который уже записан в `known_hosts`.
/// Вызывается до рукопожатия.
pub(super) fn prefer_known_key_types(
    session: &Session,
    profile: &ServerProfile,
    store: &Store,
) -> Result<(), AppError> {
    let failed = |error| format!("Could not choose the SSH host key type: {error}");
    let known_hosts = KnownHosts::load(store.known_hosts_path()?)?;
    let supported = session
        .supported_algs(MethodType::HostKey)
        .map_err(failed)?;
    let wanted = known_hosts.preferred_algorithms(&profile.host, profile.port, &supported);
    session
        .method_pref(MethodType::HostKey, &wanted.join(","))
        .map_err(failed)?;
    Ok(())
}

/// Ключ, который сервер показал при рукопожатии.
fn presented(session: &Session) -> Result<(&[u8], HostKeyType), AppError> {
    session
        .host_key()
        .ok_or_else(|| "The SSH server did not present a host key".into())
}

/// Сверяет ключ сервера с `known_hosts`. Новый и изменившийся ключи молча не
/// принимаются: отпечатки отдаются интерфейсу, чтобы решил пользователь.
/// Отозванный ключ — обычная ошибка, решать там нечего.
pub(super) fn verify_host_key(
    session: &Session,
    profile: &ServerProfile,
    store: &Store,
) -> Result<(), AppError> {
    let (key, key_type) = presented(session)?;
    let known_hosts = KnownHosts::load(store.known_hosts_path()?)?;
    let shown = fingerprint(key);
    Err(
        match known_hosts.verdict(&profile.host, profile.port, key) {
            Verdict::Trusted => return Ok(()),
            Verdict::Unknown => AppError::HostKeyUnknown(Box::new(UnknownHostKey {
                server_id: profile.id.clone(),
                host: profile.host.clone(),
                port: profile.port,
                key_type: format!("{key_type:?}"),
                fingerprint: shown,
            })),
            Verdict::Changed(previous) => AppError::HostKeyMismatch(Box::new(ChangedHostKey {
                server_id: profile.id.clone(),
                host: profile.host.clone(),
                port: profile.port,
                key_type: format!("{key_type:?}"),
                old_fingerprints: previous,
                new_fingerprint: shown,
            })),
            Verdict::Revoked => format!(
                "The host key of {} {REVOKED}, so servmgrbox does not connect. Key: {shown}",
                profile.host
            )
            .into(),
        },
    )
}

/// Снова подключается к узлу, о ключе которого спросили пользователя, и
/// возвращает этот ключ. Узел ищется в цепочке промежуточных серверов профиля.
/// Если отпечаток уже не тот, что видел пользователь, это ошибка.
fn confirmed_host_key(
    store: &Store,
    server_id: &str,
    host: &str,
    port: u16,
    expected: &str,
) -> Result<Vec<u8>, AppError> {
    let target = store.get_server(server_id)?;
    let bastions = bastions_of(&target, store)?;
    let nobody = Cancellation::default();
    let attempt = Attempt::new(store, &nobody, Entry::Fresh, None);
    let way: Vec<&ServerProfile> = std::iter::once(&target).chain(&bastions).collect();
    let mut last_shown = None;
    // Адреса могут повторяться: `127.0.0.1:22` бывает и у цели, и у
    // промежуточного сервера. Соединение идёт с дальнего конца цепочки, и
    // вопросы задаются в том же порядке.
    for (index, node) in way.into_iter().enumerate().rev() {
        if (node.host.as_str(), node.port) != (host, port) {
            continue;
        }
        // Перед узлом с номером `index` стоят промежуточные с того же номера.
        let greeted = attempt.greet(node, &bastions[index..])?;
        let (key, _) = presented(&greeted.session)?;
        let shown = fingerprint(key);
        if shown == expected {
            return Ok(key.to_vec());
        }
        last_shown = Some(shown);
    }
    Err(match last_shown {
        Some(shown) => format!(
            "The SSH host key for {host} changed again. Expected {expected}, but the server now presents {shown}. Connect again to review it."
        )
        .into(),
        None => "The SSH host-key prompt no longer matches this bastion chain".into(),
    })
}

/// Записывает ключ, который пользователь принял при первом знакомстве.
pub(crate) fn accept_host_key(
    store: &Store,
    server_id: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<(), AppError> {
    let key = confirmed_host_key(store, server_id, host, port, fingerprint)?;
    KnownHosts::accept(store.known_hosts_path()?, host, port, &key)
}

/// Заменяет прежние ключи узла ключом, с которым согласился пользователь.
pub(crate) fn replace_host_key(
    store: &Store,
    server_id: &str,
    host: &str,
    port: u16,
    fingerprint: &str,
) -> Result<(), AppError> {
    let key = confirmed_host_key(store, server_id, host, port, fingerprint)?;
    KnownHosts::replace(store.known_hosts_path()?, host, port, &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Каждый тип ключа, который файл считает проверяемым, библиотека
    /// действительно умеет запросить.
    #[test]
    fn every_checked_key_type_can_be_requested() {
        let supported = Session::new()
            .unwrap()
            .supported_algs(MethodType::HostKey)
            .unwrap();
        for key_type in crate::known_hosts::KEY_TYPES {
            let algorithm = if key_type == "ssh-rsa" {
                "rsa-sha2-512"
            } else {
                key_type
            };
            assert!(supported.contains(&algorithm), "{key_type}: {supported:?}");
        }
    }
}
