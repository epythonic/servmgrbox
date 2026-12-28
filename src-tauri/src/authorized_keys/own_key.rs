//! Ключ, которым подключено само приложение: его открытая половина нужна,
//! чтобы отметить ключ в списке и не дать удалить его по ошибке.
//!
//! Закрытый ключ не расшифровывается и сюда не попадает: открытую половину
//! находит `private_keys.rs`.

use crate::authorized_keys::OwnKey;
use crate::local_path::expand_home;
use crate::models::{AuthMethod, ServerProfile};
use crate::private_keys::public_half;
use crate::ssh_agent::blob_of;

/// Что известно о ключе, которым вошло приложение.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ConnectionKey {
    /// Вошло по паролю.
    None,
    /// Вошло по ключу, но открытую половину узнать не удалось.
    Unknown,
    /// Данные открытой половины.
    Known(Vec<u8>),
}

impl ConnectionKey {
    /// Тот ли это ключ.
    pub(super) fn is(&self, blob: &[u8]) -> OwnKey {
        match self {
            Self::None => OwnKey::No,
            Self::Unknown => OwnKey::Unknown,
            Self::Known(own) if own == blob => OwnKey::Yes,
            Self::Known(_) => OwnKey::No,
        }
    }
}

/// Ключ, которым подключается этот профиль. Читает файлы на компьютере
/// пользователя; наружу отдаёт только открытую половину.
pub(super) fn connection_key(profile: &ServerProfile) -> ConnectionKey {
    match (&profile.auth_method, profile.key_path.as_deref()) {
        (AuthMethod::Password, _) => ConnectionKey::None,
        (AuthMethod::PrivateKey, path) => path
            .and_then(|path| public_half(&expand_home(path)))
            .map_or(ConnectionKey::Unknown, ConnectionKey::Known),
        (AuthMethod::Agent, _) => profile
            .agent_key
            .as_deref()
            .and_then(blob_of)
            .map_or(ConnectionKey::Unknown, ConnectionKey::Known),
    }
}

#[cfg(test)]
mod tests {
    use super::super::line::parse_key_line;
    use super::super::line::tests::ED;
    use super::*;

    /// Свой ключ узнаётся по данным, а вход по паролю своего ключа не имеет.
    #[test]
    fn the_own_key_is_told_from_the_others() {
        let own = ConnectionKey::Known(vec![1, 2]);
        assert_eq!(own.is(&[1, 2]), OwnKey::Yes);
        assert_eq!(own.is(&[1, 3]), OwnKey::No);
        assert_eq!(ConnectionKey::Unknown.is(&[1]), OwnKey::Unknown);
        assert_eq!(ConnectionKey::None.is(&[1]), OwnKey::No);
    }

    /// Ключ агента известен из профиля: спрашивать агента для этого не нужно.
    #[test]
    fn the_key_of_an_agent_is_known() {
        let mut profile: ServerProfile = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "a", "host": "a", "port": 22, "username": "root",
            "authMethod": "agent", "agentKey": ED, "tags": [], "notes": "",
            "favorite": false, "createdAt": "", "updatedAt": "",
        }))
        .unwrap();
        let blob = parse_key_line(ED.as_bytes()).unwrap().blob;
        assert_eq!(connection_key(&profile), ConnectionKey::Known(blob));
        profile.agent_key = None;
        assert_eq!(connection_key(&profile), ConnectionKey::Unknown);
    }
}
