//! Чей процесс по его группе (cgroup): служба systemd или контейнер. Общий слой
//! «Портов» и «Процессов»; только разбор текста.
use serde::{Deserialize, Serialize};

/// Чем запущен контейнер.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerEngine {
    Docker,
    Podman,
}

/// Служба или сокет systemd, которым принадлежит порт или процесс.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemdUnit {
    pub name: String,
    /// Служба пользователя, а не системы: в «Службах» её нет.
    pub user: bool,
}

/// Похоже ли слово на идентификатор контейнера.
fn is_container_id(word: &str) -> bool {
    word.len() == 64 && word.chars().all(|sign| sign.is_ascii_hexdigit())
}

/// Контейнер, в котором работает процесс: программа и начало идентификатора.
pub(crate) fn container_of(group: &str) -> Option<(ContainerEngine, String)> {
    let mut before = "";
    for part in group.split('/') {
        let scoped = |prefix: &str| part.strip_prefix(prefix)?.strip_suffix(".scope");
        let found = if let Some(id) = scoped("docker-") {
            Some((ContainerEngine::Docker, id))
        } else if let Some(id) = scoped("libpod-") {
            Some((ContainerEngine::Podman, id))
        } else {
            (before == "docker").then_some((ContainerEngine::Docker, part))
        };
        if let Some((engine, id)) = found.filter(|(_, id)| is_container_id(id)) {
            return Some((engine, id[..12].to_string()));
        }
        before = part;
    }
    None
}

/// Единица systemd, которой принадлежит группа процессов: `ssh.service`,
/// `late.socket`. У процессов контейнера её нет: служба там своя. Менеджер
/// сеанса `user@1000.service` — тоже не служба: под ним живёт всё, что
/// запустил пользователь, и его перезапуск закрыл бы весь сеанс.
pub(crate) fn unit_of(group: &str) -> Option<SystemdUnit> {
    if container_of(group).is_some() {
        return None;
    }
    let mut found = None;
    let mut user = false;
    for part in group.split('/') {
        if part.starts_with("user@") && part.ends_with(".service") {
            user = true;
            found = None;
        } else if part.ends_with(".service") || part.ends_with(".socket") {
            found = Some(part);
        }
    }
    found.map(|name| SystemdUnit {
        name: name.to_string(),
        user,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Служба внутри контейнера не выдаётся за службу сервера.
    #[test]
    fn a_container_is_told_from_a_service() {
        let id = "ad089bbc6871a067bf81cacc18ee1135897b9d36e2e08180d1059d405cd19783";
        for (group, engine) in [
            (format!("/docker/{id}"), ContainerEngine::Docker),
            (
                format!("/system.slice/docker-{id}.scope/system.slice/nginx.service"),
                ContainerEngine::Docker,
            ),
            (
                format!("/machine.slice/libpod-{id}.scope"),
                ContainerEngine::Podman,
            ),
        ] {
            assert_eq!(
                container_of(&group),
                Some((engine, "ad089bbc6871".to_string()))
            );
            assert_eq!(unit_of(&group), None);
        }
        assert_eq!(container_of("/docker/short"), None);
        assert_eq!(unit_of("/user.slice/session-1.scope"), None);
        let session = "/user.slice/user-1000.slice/user@1000.service";
        assert_eq!(
            unit_of(&format!("{session}/app.slice/web.service")),
            Some(SystemdUnit {
                name: "web.service".to_string(),
                user: true
            })
        );
        for part in ["", "/init.scope", "/tmux-spawn-5f0c.scope"] {
            assert_eq!(unit_of(&format!("{session}{part}")), None);
        }
    }
}
