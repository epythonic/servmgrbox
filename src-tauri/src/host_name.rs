//! Похож ли текст из формы на адрес или имя компьютера. Общее для серверов и
//! туннелей; существует ли такой компьютер, здесь не проверяется.

use std::net::IpAddr;

/// Самое длинное имя компьютера (RFC 1035).
const HOST_LIMIT: usize = 253;

/// Чем плох текст.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostProblem {
    Empty,
    /// На адрес или имя не похоже.
    Bad,
}

/// Адрес или имя без пробелов по краям и скобок вокруг IPv6.
pub(crate) fn parse(text: &str) -> Result<String, HostProblem> {
    let text = text.trim();
    if text.is_empty() {
        return Err(HostProblem::Empty);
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
        Err(HostProblem::Bad)
    }
}
