//! Проверка полей туннеля до сохранения.

use crate::models::{TunnelConfig, TunnelInput, TunnelKind};
use crate::tunnel_failure::{TunnelFailure, TunnelField, TunnelReason};
use std::net::IpAddr;

/// Самое длинное имя компьютера (RFC 1035).
const HOST_LIMIT: usize = 253;

/// Адрес или имя компьютера без пробелов по краям и скобок вокруг IPv6.
/// Существует ли такой компьютер, здесь не проверяется.
fn host(text: &str, field: TunnelField) -> Result<String, TunnelFailure> {
    let text = text.trim();
    if text.is_empty() {
        return Err(TunnelFailure::field(TunnelReason::Empty, field));
    }
    let bare = text
        .strip_prefix('[')
        .and_then(|text| text.strip_suffix(']'))
        .unwrap_or(text);
    let is_name = bare.len() <= HOST_LIMIT
        && !bare.starts_with(['-', '.'])
        && bare
            .chars()
            .all(|sign| sign.is_alphanumeric() || matches!(sign, '-' | '_' | '.'))
        // Четыре числа через точку — адрес с опиской, а не имя.
        && !bare.chars().all(|sign| sign.is_ascii_digit() || sign == '.');
    if bare.parse::<IpAddr>().is_ok() || (bare == text && is_name) {
        Ok(bare.to_string())
    } else {
        Err(TunnelFailure::field(TunnelReason::BadHost, field))
    }
}

/// Номер порта.
fn port(number: u32, field: TunnelField) -> Result<u16, TunnelFailure> {
    u16::try_from(number)
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| TunnelFailure::field(TunnelReason::BadPort, field))
}

/// Туннель из полей формы или отказ, который называет поле. Новый получает
/// идентификатор.
pub fn check(input: &TunnelInput) -> Result<TunnelConfig, TunnelFailure> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(TunnelFailure::field(TunnelReason::Empty, TunnelField::Name));
    }
    let bind_host = host(&input.bind_host, TunnelField::BindHost)?;
    let bind_port = port(input.bind_port, TunnelField::BindPort)?;
    let (target_host, target_port) = if input.kind == TunnelKind::Socks {
        // Адрес проверяется ещё раз при запуске: имя могло начать значить другое.
        let is_loopback = bind_host.eq_ignore_ascii_case("localhost")
            || bind_host
                .parse::<IpAddr>()
                .is_ok_and(|address| address.is_loopback());
        if !is_loopback {
            return Err(TunnelFailure::field(
                TunnelReason::NotLoopback,
                TunnelField::BindHost,
            ));
        }
        // В базе порт обязателен; цель прокси называет программа.
        (String::new(), 1)
    } else {
        (
            host(&input.target_host, TunnelField::TargetHost)?,
            port(input.target_port, TunnelField::TargetPort)?,
        )
    };
    let id = input
        .id
        .clone()
        .filter(|id| !id.trim().is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    Ok(TunnelConfig {
        id,
        server_id: input.server_id.clone(),
        name: name.to_string(),
        kind: input.kind,
        bind_host,
        bind_port,
        target_host,
        target_port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Правильно заполненная форма.
    fn input(kind: TunnelKind) -> TunnelInput {
        TunnelInput {
            id: None,
            server_id: "s".into(),
            name: " database ".into(),
            kind,
            bind_host: "localhost".into(),
            bind_port: 5432,
            target_host: " db.internal ".into(),
            target_port: 5432,
        }
    }

    /// Поля принимаются без пробелов по краям и скобок вокруг IPv6.
    #[test]
    fn good_fields_are_tidied() {
        let mut form = input(TunnelKind::Local);
        form.bind_host = "[::1]".into();
        let tunnel = check(&form).unwrap();
        assert_eq!(
            (
                tunnel.name.as_str(),
                tunnel.bind_host.as_str(),
                tunnel.target_host.as_str()
            ),
            ("database", "::1", "db.internal")
        );
        assert!(!tunnel.id.is_empty());
        form.id = Some("same".into());
        assert_eq!(check(&form).unwrap().id, "same");
    }

    /// Отказ называет поле и причину.
    #[test]
    fn a_bad_field_is_named() {
        let refused = |kind, change: fn(&mut TunnelInput)| {
            let mut form = input(kind);
            change(&mut form);
            let failure = check(&form).unwrap_err();
            (failure.reason, failure.field.unwrap())
        };
        let local = TunnelKind::Local;
        assert_eq!(
            refused(local, |form| form.name = " ".into()),
            (TunnelReason::Empty, TunnelField::Name)
        );
        for port in [0, 65_536] {
            let mut form = input(local);
            form.bind_port = port;
            assert_eq!(check(&form).unwrap_err().field, Some(TunnelField::BindPort));
        }
        assert_eq!(
            refused(local, |form| form.target_port = 0),
            (TunnelReason::BadPort, TunnelField::TargetPort)
        );
        assert_eq!(
            refused(local, |form| form.target_host = String::new()),
            (TunnelReason::Empty, TunnelField::TargetHost)
        );
        for odd in [
            "a b",
            "http://x",
            "10.0.0.256",
            "10.0.0",
            "-x",
            "x:80",
            "[name]",
            "*",
        ] {
            let mut form = input(local);
            form.target_host = odd.into();
            assert_eq!(
                check(&form).unwrap_err().reason,
                TunnelReason::BadHost,
                "{odd}"
            );
        }
    }

    /// Прокси слушает только этот компьютер, а цель ему не нужна.
    #[test]
    fn a_proxy_needs_no_target_and_no_other_computers() {
        let mut form = input(TunnelKind::Socks);
        form.target_host = "  ".into();
        form.target_port = 0;
        assert_eq!(check(&form).unwrap().target_host, "");
        for open in ["0.0.0.0", "::", "192.168.0.2", "my-computer"] {
            form.bind_host = open.into();
            let failure = check(&form).unwrap_err();
            assert_eq!(
                (failure.reason, failure.field),
                (TunnelReason::NotLoopback, Some(TunnelField::BindHost))
            );
        }
    }
}
