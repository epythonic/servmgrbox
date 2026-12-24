//! Параметры перед ключом в `authorized_keys`: `from="…"`, `command="…"`,
//! `expiry-time="…"` и другие.
//!
//! Правила повторяют `sshauthopt_parse` из OpenSSH и сверены с работающими
//! sshd 8.9, 9.2 и 10.6: строку с ошибкой в параметрах sshd пропускает целиком,
//! будто ключа в ней нет. Слово, которого здесь нет, ошибкой не считается: его
//! может знать sshd новее.

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, NaiveTime};
use std::net::IpAddr;

/// Параметры без значения.
const FLAGS: [&str; 9] = [
    "restrict",
    "cert-authority",
    "port-forwarding",
    "agent-forwarding",
    "x11-forwarding",
    "touch-required",
    "verify-required",
    "pty",
    "user-rc",
];
/// Параметры из `FLAGS`, перед которыми sshd не принимает `no-`.
const NEVER_NEGATED: [&str; 2] = ["restrict", "cert-authority"];
/// Параметры со значением в кавычках.
const VALUED: [&str; 8] = [
    "command",
    "principals",
    "from",
    "expiry-time",
    "environment",
    "permitopen",
    "permitlisten",
    "tunnel",
];

/// Наибольший номер устройства `tun`, который принимает sshd.
const LAST_TUNNEL: u32 = 0x7fff_fffd;

/// Срок действия ключа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Expiry {
    pub at: NaiveDateTime,
    /// Время записано по UTC, а не по часам сервера.
    pub utc: bool,
}

/// Что разрешают и запрещают параметры ключа.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct KeyOptions {
    /// Адреса, с которых ключ принимается, как записаны.
    pub from: Option<String>,
    /// Единственная команда, которую выполнит вход этим ключом.
    pub command: Option<String>,
    /// Все указанные сроки: действует самый ранний.
    pub expires: Vec<Expiry>,
    /// Ключ — центр сертификации: пускают не его, а подписанные им сертификаты.
    pub authority: bool,
    /// Стоит `restrict`: терминал и пересылки выключены.
    pub restricted: bool,
    /// Слова, которых приложение не знает.
    pub unknown: Vec<String>,
    /// Параметры записаны с ошибкой: sshd пропустит строку.
    pub broken: bool,
    /// Срок записан так, что sshd его не прочтёт и пропустит строку.
    pub bad_expiry: bool,
}

/// Читает значение в кавычках с начала `text`. Возвращает его без кавычек и
/// остаток; `None`, если кавычек нет или вторая потеряна.
fn dequote(text: &[u8]) -> Option<(String, &[u8])> {
    let mut rest = text.strip_prefix(b"\"")?;
    let mut value = Vec::new();
    loop {
        match rest {
            [b'\\', b'"', tail @ ..] => {
                value.push(b'"');
                rest = tail;
            }
            [b'"', tail @ ..] => return Some((String::from_utf8_lossy(&value).to_string(), tail)),
            [byte, tail @ ..] => {
                value.push(*byte);
                rest = tail;
            }
            [] => return None,
        }
    }
}

/// Читает срок: `YYYYMMDD`, `YYYYMMDDHHMM` или `YYYYMMDDHHMMSS`, после которых
/// может стоять `Z` или `UTC`. Лишние дни месяца sshd переносит на следующий.
fn parse_expiry(text: &str) -> Option<Expiry> {
    let upper = text.to_ascii_uppercase();
    let stripped = upper
        .strip_suffix("UTC")
        .or_else(|| upper.strip_suffix('Z'));
    let digits = stripped.unwrap_or(&upper);
    if !matches!(digits.len(), 8 | 12 | 14) || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize, to: usize| {
        digits
            .get(from..to)
            .map_or(Some(0), |value| value.parse::<u32>().ok())
    };
    let day = part(6, 8).filter(|day| (1..=31).contains(day))?;
    let date = NaiveDate::from_ymd_opt(i32::try_from(part(0, 4)?).ok()?, part(4, 6)?, 1)?
        .checked_add_days(Days::new(u64::from(day) - 1))?;
    // Високосную секунду sshd принимает; для сравнения она не важна.
    let second = part(12, 14).filter(|second| *second <= 60)?.min(59);
    let time = NaiveTime::from_hms_opt(part(8, 10)?, part(10, 12)?, second)?;
    let at = date.and_time(time);
    // Начало отсчёта времени sshd считает ошибкой, а не сроком.
    (at > DateTime::UNIX_EPOCH.naive_utc()).then_some(Expiry {
        at,
        utc: stripped.is_some(),
    })
}

/// Есть ли в списке адресов подсеть, маска которой не сходится с адресом
/// (`127.0.0.1/8`): из-за одной такой sshd отвергает весь список.
fn has_a_loose_mask(from: &str) -> bool {
    from.split(',').any(|pattern| {
        let Some((address, mask)) = pattern.trim_start_matches('!').split_once('/') else {
            return false;
        };
        let (Ok(address), Ok(mask)) = (address.parse::<IpAddr>(), mask.parse::<u32>()) else {
            return false;
        };
        match address {
            IpAddr::V4(address) => {
                mask <= 128 && (mask > 32 || address.to_bits().checked_shl(mask).unwrap_or(0) != 0)
            }
            IpAddr::V6(address) => {
                mask <= 128 && address.to_bits().checked_shl(mask).unwrap_or(0) != 0
            }
        }
    })
}

/// Порт из записи «узел:порт» так, как его находит sshd: узел кончается первым
/// двоеточием или косой чертой, а IPv6 пишется в квадратных скобках. `None` —
/// порта в записи нет. Пустой узел sshd принимает.
fn port_of(place: &str) -> Option<&str> {
    let rest = match place.strip_prefix('[') {
        Some(inside) => inside.split_once(']')?.1,
        None => &place[place.find([':', '/'])?..],
    };
    rest.strip_prefix([':', '/'])
}

/// Что sshd скажет о порте в `permitopen` и `permitlisten`: `Some(true)` —
/// примет, `Some(false)` — ошибка, `None` — зависит от имён служб сервера.
fn port_is_valid(port: &str) -> Option<bool> {
    if port == "*" {
        return Some(true);
    }
    if port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(port.parse::<u16>().is_ok_and(|port| port > 0));
    }
    // Имя службы не содержит разделителей узла и порта.
    port.contains([':', '/']).then_some(false)
}

/// Добавляет параметр со значением. Повтор, для которого sshd знает только
/// одно значение, — ошибка.
fn apply(options: &mut KeyOptions, name: &str, value: String, seen_principals: &mut bool) {
    let once = |slot: &mut Option<String>, broken: &mut bool, value: String| {
        *broken |= slot.replace(value).is_some();
    };
    match name {
        "command" => once(&mut options.command, &mut options.broken, value),
        "from" => {
            // Пустой список не подходит никому.
            options.broken |= value.is_empty() || has_a_loose_mask(&value);
            once(&mut options.from, &mut options.broken, value);
        }
        "principals" => {
            options.broken |= *seen_principals;
            *seen_principals = true;
        }
        "expiry-time" => match parse_expiry(&value) {
            Some(expiry) => options.expires.push(expiry),
            None => options.bad_expiry = true,
        },
        "environment" => {
            let named = value.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            });
            options.broken |= !named;
        }
        "permitopen" | "permitlisten" => {
            let port = if name == "permitlisten" && !value.contains(':') {
                value.as_str()
            } else {
                port_of(&value).unwrap_or("0")
            };
            match port_is_valid(port) {
                Some(valid) => options.broken |= !valid,
                None => options.unknown.push(format!("{name}=\"{value}\"")),
            }
        }
        // Остаётся `tunnel`: номер устройства или `any`.
        _ => {
            options.broken |= !value.eq_ignore_ascii_case("any")
                && !value
                    .parse::<u32>()
                    .is_ok_and(|number| number <= LAST_TUNNEL);
        }
    }
}

/// Разбирает поле параметров целиком.
pub(super) fn parse_options(text: &[u8]) -> KeyOptions {
    let mut options = KeyOptions::default();
    let mut seen_principals = false;
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|byte| matches!(byte, b',' | b'=' | b'"'))
            .unwrap_or(rest.len());
        let written = String::from_utf8_lossy(&rest[..end]).to_string();
        let name = written.to_ascii_lowercase();
        rest = &rest[end..];
        let mut value = None;
        if let Some(tail) = rest.strip_prefix(b"=") {
            let Some((text, tail)) = dequote(tail) else {
                options.broken = true;
                return options;
            };
            value = Some(text);
            rest = tail;
        }
        match (value, name.as_str()) {
            // Лишние запятые sshd не замечает.
            (None, "") => {}
            (None, "restrict") => options.restricted = true,
            (None, "cert-authority") => options.authority = true,
            (None, name) if FLAGS.contains(&name) => {}
            (None, name)
                if name
                    .strip_prefix("no-")
                    .is_some_and(|flag| FLAGS.contains(&flag)) =>
            {
                options.broken |= NEVER_NEGATED.contains(&&name[3..]);
            }
            (Some(value), name) if VALUED.contains(&name) => {
                apply(&mut options, name, value, &mut seen_principals);
            }
            // Известное слово, но без положенного значения или с лишним.
            (_, name) if FLAGS.contains(&name) || VALUED.contains(&name) || name.is_empty() => {
                options.broken = true;
            }
            (Some(_), name)
                if name
                    .strip_prefix("no-")
                    .is_some_and(|flag| FLAGS.contains(&flag)) =>
            {
                options.broken = true;
            }
            _ => options.unknown.push(written),
        }
        // После параметра бывает только запятая.
        match rest.strip_prefix(b",") {
            Some(tail) => rest = tail,
            None if rest.is_empty() => {}
            None => {
                options.broken = true;
                return options;
            }
        }
    }
    // Имена для сертификатов при обычном ключе: sshd такой ключ не примет.
    options.broken |= seen_principals && !options.authority;
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Разбирает параметры, записанные текстом.
    fn parsed(text: &str) -> KeyOptions {
        parse_options(text.as_bytes())
    }

    /// Записи, которые настоящий sshd принял, ошибкой не названы.
    #[test]
    fn options_sshd_accepts_are_not_called_broken() {
        for text in [
            "no-pty",
            "no-pty,",
            ",no-pty",
            "NO-PTY",
            "restrict,pty",
            "touch-required",
            "verify-required",
            "command=\"echo \\\"in\\\"\"",
            "from=\"127.0.0.1\",no-X11-forwarding",
            "from=\"*,!127.0.0.1\"",
            "from=\"10.0.0.0/8,fd00::/8,host.example\"",
            "environment=\"A=b\"",
            "permitopen=\"h:*\"",
            "permitopen=\"[::1]:80\"",
            "permitopen=\":80\"",
            "expiry-time=\"20990101235960\"",
            "permitlisten=\"8080\"",
            "tunnel=\"1\"",
            "cert-authority,principals=\"a\"",
            "expiry-time=\"20990101\"",
            "expiry-time=\"20990101Z\"",
            "expiry-time=\"20990231\"",
        ] {
            let options = parsed(text);
            assert!(!options.broken && !options.bad_expiry, "{text}");
            assert!(options.unknown.is_empty(), "{text}");
        }
    }

    /// Записи, из-за которых настоящий sshd пропустил строку, названы ошибкой.
    #[test]
    fn options_sshd_refuses_are_called_broken() {
        for text in [
            "command=\"a\",command=\"a\"",
            "from=\"127.0.0.1\",from=\"127.0.0.1\"",
            "command=echo",
            "command",
            "command=\"echo",
            "no-pty=\"x\"",
            "pty=\"x\"",
            "no-restrict",
            "no-cert-authority",
            "environment=\"1 2\"",
            "permitopen=\"nonsense\"",
            "permitopen=\"h:0\"",
            "tunnel=\"x\"",
            "tunnel=\"4294967295\"",
            "permitopen=\"::1/80\"",
            "permitopen=\"[::1]\"",
            "permitlisten=\"99999\"",
            "from=\"\"",
            "principals=\"a\"",
            "from=\"127.0.0.1/8\"",
            "from=\"10.0.0.0/33\"",
            "from=\"fd00::1/8\"",
            "command=\"a\"b",
        ] {
            assert!(parsed(text).broken, "{text}");
        }
    }

    /// Незнакомое слово названо, но ошибкой не считается.
    #[test]
    fn an_unknown_word_is_named_and_not_called_an_error() {
        let options = parsed("no-pty,brand-new,other=\"a, b\",permitopen=\"h:http\"");
        assert_eq!(
            options.unknown,
            ["brand-new", "other", "permitopen=\"h:http\""]
        );
        assert!(!options.broken);
    }

    /// Ограничения прочитаны без кавычек и обратных косых черт.
    #[test]
    fn limits_are_read_as_sshd_reads_them() {
        let options = parsed(
            "restrict,command=\"sh -c \\\"a, b\\\"\",from=\"10.0.0.1,*.lan\",cert-authority",
        );
        assert_eq!(options.command.as_deref(), Some("sh -c \"a, b\""));
        assert_eq!(options.from.as_deref(), Some("10.0.0.1,*.lan"));
        assert!(options.restricted && options.authority);
    }

    /// Срок читается так же, как это делает sshd.
    #[test]
    fn expiry_times_are_read_as_sshd_reads_them() {
        let shown =
            |text: &str| parse_expiry(text).map(|expiry| (expiry.at.to_string(), expiry.utc));
        for (text, at, utc) in [
            ("20990101", "2099-01-01 00:00:00", false),
            ("209901012359", "2099-01-01 23:59:00", false),
            ("20990101235958", "2099-01-01 23:59:58", false),
            ("20990101Z", "2099-01-01 00:00:00", true),
            ("20990101utc", "2099-01-01 00:00:00", true),
            ("20990231", "2099-03-03 00:00:00", false),
        ] {
            assert_eq!(shown(text), Some((at.to_string(), utc)), "{text}");
        }
        for text in [
            "",
            "tomorrow",
            "2099010100",
            "20991301",
            "20990132",
            "209901012460",
            "19700101",
            "2099-01-01",
            "２０９９",
        ] {
            assert_eq!(shown(text), None, "{text}");
        }
        assert!(parsed("expiry-time=\"tomorrow\"").bad_expiry);
        assert_eq!(
            parsed("expiry-time=\"20990101\",expiry-time=\"20200101\"")
                .expires
                .len(),
            2
        );
    }
}
