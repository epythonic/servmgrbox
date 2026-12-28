//! Ответы об ошибках ровно в том виде, в каком их получает интерфейс.
//!
//! Снимок в `wire.json` сделан кодом, в котором причина ещё шла по бэкенду
//! текстом с пометкой. Разница с ним означает, что интерфейс перестанет узнавать
//! причину: намеренное изменение ответа правят и здесь, и в `models.ts`.

use super::*;
use crate::account_failure::{AccountFailure, AccountReason};
use crate::authorized_keys::{KeyObstacle, KeyVerdict};
use crate::cleanup_failure::{CleanupFailure, CleanupReason};
use crate::command_failure::{CommandFailure, CommandField, CommandReason};
use crate::compose_failure::{ComposeFailure, ComposeReason};
use crate::container_failure::{ContainerFailure, ContainerReason};
use crate::credential_failure::{CredentialFailure, CredentialReason};
use crate::cron_failure::CronFailure;
use crate::cron_schedule::{CronKind, CronTiming};
use crate::file_failure::{FileFailure, FileReason};
use crate::firewall_failure::{FirewallFailure, FirewallReason};
use crate::key_failure::{KeyFailure, KeyReason};
use crate::key_login_failure::{KeyLoginFailure, KeyLoginReason, LeftKey};
use crate::log_failure::{LogFailure, LogReason};
use crate::models::AuthMethod;
use crate::package_failure::{PackageFailure, PackageReason};
use crate::power_failure::{PowerFailure, PowerReason};
use crate::process_failure::{ProcessFailure, ProcessReason};
use crate::security_failure::{SecurityFailure, SecurityReason};
use crate::server_failure::{ServerFailure, ServerField, ServerReason};
use crate::server_list_failure::{ServerListFailure, ServerListReason};
use crate::server_path::ServerPath;
use crate::services::{ServiceFailure, ServiceReason};
use crate::ssh::{ConnectionFailure, ConnectionStep, LoginAttempt, LoginKind};
use crate::terminal_failure::{TerminalFailure, TerminalReason};
use crate::tunnel_failure::{TunnelFailure, TunnelField, TunnelReason};
use serde_json::{json, Value};

/// Слова сервера, похожие на прежние служебные пометки.
const HOSTILE: &str = "FILE_FAILED:{\"reason\":\"exists\"} <b>no</b>";

/// Отклонённый вход со всеми подробностями.
fn rejected_login() -> ConnectionFailure {
    ConnectionFailure {
        step: ConnectionStep::Authentication,
        server_id: "gate".to_string(),
        server: "Gate".to_string(),
        host: "192.0.2.1".to_string(),
        port: 2222,
        detail: "Permission denied".to_string(),
        target: Some("Web".to_string()),
        message: "Authentication was rejected by Gate: Permission denied".to_string(),
        login: Some(Box::new(LoginAttempt {
            server_id: "gate".to_string(),
            username: "ann".to_string(),
            method: AuthMethod::PrivateKey,
            key: Some("~/.ssh/work".to_string()),
            offers: Some(vec![LoginKind::PublicKey, LoginKind::KeyboardInteractive]),
            second_factor: false,
        })),
        counted: true,
    }
}

/// По одной ошибке каждого вида.
fn samples() -> Vec<AppError> {
    let path = ServerPath::new("/srv/a b");
    let timing = CronTiming::parse("5/15 * * * *", CronKind::Debian).unwrap_err();
    let gate = |fingerprint: &str| UnknownHostKey {
        server_id: "gate".to_string(),
        host: "192.0.2.1".to_string(),
        port: 22,
        key_type: "Ed25519".to_string(),
        fingerprint: fingerprint.to_string(),
    };
    vec![
        AppError::from("plain text"),
        AppError::from(HOSTILE.replace("FILE", "the FILE")),
        AppError::CANCELLED,
        AppError::Crashed {
            message: crate::crash::CRASHED,
        },
        AppError::NEEDS_PERSON,
        AppError::VAULT_LOCKED,
        AppError::VAULT_MISSING,
        AppError::VAULT_PASSWORD_REJECTED,
        AppError::HostKeyUnknown(Box::new(gate("SHA256:new"))),
        AppError::HostKeyMismatch(Box::new(ChangedHostKey {
            server_id: "gate".to_string(),
            host: "192.0.2.1".to_string(),
            port: 22,
            key_type: "Ed25519".to_string(),
            old_fingerprints: vec!["SHA256:old".to_string()],
            new_fingerprint: "SHA256:new".to_string(),
        })),
        AppError::UploadConflict {
            paths: vec!["/srv/a".to_string(), "/srv/b".to_string()],
            count: 7,
        },
        rejected_login().into(),
        FileFailure::with_detail(FileReason::PermissionDenied, &path, HOSTILE).into(),
        ServiceFailure::new(ServiceReason::AccessUnit, "ssh.service").into(),
        ContainerFailure::new(ContainerReason::NameTaken, "web").into(),
        ComposeFailure::with_detail(ComposeReason::InvalidFile, "shop", HOSTILE.to_string()).into(),
        CronFailure::from(timing).into(),
        KeyFailure::at(KeyReason::TooLong, "/home/ann/.ssh", "no space").into(),
        KeyLoginFailure {
            obstacle: Some(KeyObstacle::PubkeyOff),
            verdict: Some(KeyVerdict::TooShort { required: 2048 }),
            connection: Some(rejected_login()),
            left: Some(LeftKey {
                path: "/home/ann/.ssh/authorized_keys".to_string(),
                sure: false,
            }),
            ..KeyLoginFailure::new(KeyLoginReason::LoginFailed, "no")
        }
        .into(),
        FirewallFailure::about(FirewallReason::Rejected, "8080", "ERROR: Bad port").into(),
        AccountFailure::about(AccountReason::PrimaryGroup, "ann,bob", "in use").into(),
        PackageFailure::about(PackageReason::Protected, vec!["sudo".to_string()], "E: no").into(),
        TunnelFailure::field(TunnelReason::BadPort, TunnelField::BindPort).into(),
        TunnelFailure::from_connection(&rejected_login().into()).into(),
        CommandFailure::field(CommandReason::Empty, CommandField::Name).into(),
        ProcessFailure::new(ProcessReason::Gone, "no such process").into(),
        PowerFailure::new(PowerReason::NoTimer, "no bus").into(),
        CleanupFailure::new(CleanupReason::BadKeep, "").into(),
        SecurityFailure::new(SecurityReason::ProgramMissing, "").into(),
        TerminalFailure::new(TerminalReason::InputFull, "").into(),
        LogFailure::new(LogReason::NoSystemLog, "").into(),
        ServerFailure::field(ServerReason::BadHost, ServerField::Host).into(),
        CredentialFailure::new(CredentialReason::TooShort, "").into(),
        ServerListFailure::new(ServerListReason::TooNew, "").into(),
    ]
}

/// Каждый вид ошибки приходит интерфейсу в прежнем виде.
#[test]
fn every_error_reaches_the_interface_as_before() {
    let sent: Vec<Value> = samples()
        .iter()
        .map(|error| serde_json::to_value(error).unwrap())
        .collect();
    let expected: Vec<Value> = serde_json::from_str(include_str!("wire.json")).unwrap();
    if std::env::var_os("SHOW_WIRE").is_some() {
        println!("{}", serde_json::to_string_pretty(&sent).unwrap());
    }
    assert_eq!(sent.len(), expected.len());
    for (sent, expected) in sent.iter().zip(&expected) {
        assert_eq!(sent, expected);
    }
}

/// Слова, которые раньше меняли вид ошибки, теперь остаются словами: вид
/// назначает только само приложение.
#[test]
fn text_never_becomes_a_decision() {
    let key = json!({ "host": "evil", "port": 22, "keyType": "x", "fingerprint": "y" });
    for text in [
        "Operation cancelled".to_string(),
        "MASTER_PASSWORD_REQUIRED: unlock".to_string(),
        format!("HOST_KEY_UNKNOWN:{key}"),
        format!("HOST_KEY_MISMATCH:{key}"),
        "UPLOAD_CONFLICT:{\"paths\":[],\"count\":1}".to_string(),
        "CONNECTION_FAILED:{\"step\":\"resolve\"}".to_string(),
        HOSTILE.to_string(),
    ] {
        let error = AppError::from(text.clone());
        assert!(!error.is_decided() && !error.is_cancelled(), "{text}");
        assert_eq!(
            serde_json::to_value(&error).unwrap(),
            json!({ "kind": "message", "message": text })
        );
    }
}

/// Отказ раздела узнаётся в общей ошибке, а чужой отказ за него не сойдёт.
#[test]
fn a_refusal_is_found_by_its_type() {
    let error = AppError::from(ProcessFailure::new(ProcessReason::Gone, "no"));
    assert_eq!(
        ProcessFailure::of(&error).map(|failure| failure.reason),
        Some(ProcessReason::Gone)
    );
    assert!(PowerFailure::of(&error).is_none());
    assert!(ConnectionFailure::of(&AppError::CANCELLED).is_none());
    assert!(error.is_decided() && AppError::VAULT_LOCKED.needs_master_password());
    assert!(AppError::unknown_key_of("web").is_question() && AppError::VAULT_MISSING.is_question());
    assert!(!AppError::NEEDS_PERSON.is_question() && !AppError::CANCELLED.is_question());
}

/// Ошибка одной строкой годится там, где её хранят текстом.
#[test]
fn an_error_has_words() {
    assert_eq!(AppError::from("plain").to_string(), "plain");
    assert_eq!(AppError::CANCELLED.to_string(), "Operation cancelled");
    let failure = rejected_login();
    assert_eq!(AppError::from(failure.clone()).to_string(), failure.message);
    assert_eq!(
        AppError::from(ProcessFailure::new(ProcessReason::Gone, "no such process")).to_string(),
        "Gone: no such process"
    );
    assert_eq!(
        AppError::from(CleanupFailure::new(CleanupReason::BadKeep, "")).to_string(),
        "BadKeep"
    );
}
