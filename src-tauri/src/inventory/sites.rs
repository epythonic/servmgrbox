//! Имена сайтов: ответ `scripts/site_names.sh` и правила Traefik в метках
//! контейнеров. Только текст, без обращения к серверу.

use crate::inventory::{InventoryContent, InventorySite, WebServer};
use crate::script_output::sections;
use crate::AppError;
use serde_json::Value;
use std::collections::BTreeSet;

/// Имя узла без точки в конце, строчными буквами; `None` — это не имя сайта.
/// `localhost` стоит в настройках каждого nginx и ничего не говорит.
fn site_name(text: &str) -> Option<String> {
    let name = text.trim().trim_end_matches('.').to_ascii_lowercase();
    let fits = !name.is_empty()
        && name.len() <= 253
        && name.chars().any(|sign| sign.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|sign| sign.is_ascii_alphanumeric() || matches!(sign, '.' | '-' | '_' | '*'));
    (fits && name != "localhost" && !name.starts_with("localhost.")).then_some(name)
}

/// Имена сайтов из ответа скрипта; второе значение — прочитано ли всё. Ответ
/// без конца — ошибка: пропавшее имя выглядело бы снятым сайтом.
pub(super) fn parse(output: &str, mark: &str) -> Result<(InventoryContent, bool), AppError> {
    let parts = sections(output, mark);
    if !parts.contains_key("end") {
        return Err("The server returned an incomplete list of sites".into());
    }
    let mut items = Vec::new();
    let mut servers = Vec::new();
    let mut unread_files = 0;
    for (server, names, unread) in [
        (WebServer::Nginx, "nginx", "nginx-unread"),
        (WebServer::Apache, "apache", "apache-unread"),
    ] {
        let Some(lines) = parts.get(names) else {
            continue;
        };
        servers.push(server);
        unread_files += parts
            .get(unread)
            .and_then(|lines| lines.first()?.parse::<u32>().ok())
            .ok_or("The server returned an incomplete list of sites")?;
        let names: BTreeSet<_> = lines.iter().filter_map(|line| site_name(line)).collect();
        items.extend(names.into_iter().map(|name| InventorySite { name, server }));
    }
    let whole = unread_files == 0 && !parts.contains_key("cut");
    let content = InventoryContent::Sites {
        items,
        servers,
        unread_files,
    };
    Ok((content, whole))
}

/// Имена из правила Traefik: `` Host(`a`, `b`) `` и `HostSNI`, а у первой версии —
/// `Host:a,b`. Отрицания и выражения (`HostRegexp`) пропущены: это не имена.
fn rule_names(rule: &str) -> Vec<String> {
    let mut names = Vec::new();
    for word in ["Host(", "HostSNI("] {
        for (at, _) in rule.match_indices(word) {
            let before = rule[..at].trim_end().chars().next_back();
            if before.is_some_and(|sign| sign == '!' || sign.is_ascii_alphanumeric()) {
                continue;
            }
            let inside = &rule[at + word.len()..];
            let inside = &inside[..inside.find(')').unwrap_or(inside.len())];
            // Имена стоят в кавычках, поэтому они — каждый второй кусок.
            names.extend(
                inside
                    .split(['`', '"', '\''])
                    .skip(1)
                    .step_by(2)
                    .filter_map(site_name),
            );
        }
    }
    for part in rule.split(';') {
        if let Some(list) = part.trim().strip_prefix("Host:") {
            names.extend(list.split(',').filter_map(site_name));
        }
    }
    names
}

/// Имена сайтов, которые Traefik отдаёт контейнеру с этими метками. Остальные
/// метки отброшены: в них бывают пароли.
pub(super) fn traefik_names(labels: &Value) -> Vec<String> {
    let Some(labels) = labels.as_object() else {
        return Vec::new();
    };
    let label = |name: &str| labels.get(name).and_then(Value::as_str);
    if label("traefik.enable").is_some_and(|word| word.eq_ignore_ascii_case("false")) {
        return Vec::new();
    }
    let names: BTreeSet<_> = labels
        .iter()
        .filter(|(name, _)| {
            name.as_str() == "traefik.frontend.rule"
                || (name.ends_with(".rule")
                    && ["traefik.http.routers.", "traefik.tcp.routers."]
                        .iter()
                        .any(|start| name.starts_with(start)))
        })
        .filter_map(|(_, rule)| rule.as_str())
        .flat_map(rule_names)
        .collect();
    names.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Имена с их источником, без повторов и без того, что сайтом не является.
    #[test]
    fn names_are_read_with_their_source() {
        let output = "M nginx\nShop.example.ru\nshop.example.ru.\nlocalhost\n*\n*.cdn.example\n\
            M nginx-unread\n0\nM apache\nblog.example\n<b>x</b>\nM apache-unread\n0\nM end\n";
        let (content, whole) = parse(output, "M").unwrap();
        assert!(whole);
        let site = |name: &str, server| InventorySite {
            name: name.to_string(),
            server,
        };
        assert_eq!(
            content,
            InventoryContent::Sites {
                items: vec![
                    site("*.cdn.example", WebServer::Nginx),
                    site("shop.example.ru", WebServer::Nginx),
                    site("blog.example", WebServer::Apache),
                ],
                servers: vec![WebServer::Nginx, WebServer::Apache],
                unread_files: 0,
            }
        );
    }

    /// Непрочитанный файл посчитан, предел назван, а сервер без веб-сервера —
    /// это прочитанный ответ, а не неполный.
    #[test]
    fn what_was_not_read_is_told() {
        let unread = "M nginx\na.example\nM nginx-unread\n2\nM end\n";
        let (content, whole) = parse(unread, "M").unwrap();
        assert!(!whole);
        assert!(matches!(
            content,
            InventoryContent::Sites {
                unread_files: 2,
                ..
            }
        ));
        assert!(
            !parse("M nginx\nM nginx-unread\n0\nM cut\nM end\n", "M")
                .unwrap()
                .1
        );
        let (content, whole) = parse("M end\n", "M").unwrap();
        assert!(whole);
        assert!(matches!(content, InventoryContent::Sites { servers, .. } if servers.is_empty()));
    }

    /// Оборванный ответ — ошибка, а не короткий список.
    #[test]
    fn a_broken_answer_is_not_a_short_one() {
        for output in ["", "M nginx\na.example\n", "M nginx\na.example\nM end\n"] {
            assert!(parse(output, "M").is_err(), "{output:?}");
        }
    }

    /// Правила трёх версий Traefik; отрицания, выражения и остальные метки
    /// ничего не дают.
    #[test]
    fn traefik_rules_give_only_names() {
        let labels = json!({
            "traefik.http.routers.shop.rule": "Host(`shop.example`, `www.shop.example`) && PathPrefix(`/api`)",
            "traefik.http.routers.b.rule": "Host(\"b.example\") || Host(`c.example`) && !Host(`not.example`)",
            "traefik.http.routers.r.rule": "HostRegexp(`{sub:[a-z]+}.example`)",
            "traefik.tcp.routers.db.rule": "HostSNI(`*`) || HostSNI(`db.example`)",
            "traefik.frontend.rule": "Host:old.example,older.example;PathPrefix:/x",
            "traefik.http.middlewares.auth.basicauth.users": "admin:$apr1$secret",
            "maintainer": "Host(`label.example`)",
        });
        assert_eq!(
            traefik_names(&labels),
            [
                "b.example",
                "c.example",
                "db.example",
                "old.example",
                "older.example",
                "shop.example",
                "www.shop.example"
            ]
        );
        assert!(traefik_names(&Value::Null).is_empty());
        let disabled = json!({
            "traefik.enable": "false",
            "traefik.http.routers.a.rule": "Host(`a.example`)",
        });
        assert!(traefik_names(&disabled).is_empty());
    }

    /// Оборванное правило не роняет разбор.
    #[test]
    fn a_strange_rule_is_harmless() {
        for rule in ["Host(", "Host(`", "Host(`a", "Host(`я`)", "!", "Host:"] {
            assert!(rule_names(rule).len() <= 1, "{rule}");
        }
    }
}
