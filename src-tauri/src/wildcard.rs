//! Сравнение по шаблону OpenSSH: `*` — любая строка, `?` — любой символ. Так
//! пишут имена серверов в `known_hosts` и в `~/.ssh/config`.

/// Подходит ли `text` под шаблон целиком.
pub(crate) fn matches(pattern: &[u8], text: &[u8]) -> bool {
    let (mut p, mut t) = (0, 0);
    let mut star = None;
    while t < text.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some((star_p, star_t)) = star {
            // Последняя звёздочка забирает на символ больше.
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, t));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|symbol| *symbol == b'*')
}

#[cfg(test)]
mod tests {
    use super::matches;

    /// Звёздочка, вопрос и точное имя.
    #[test]
    fn patterns_are_matched_as_a_whole() {
        for (pattern, text, wanted) in [
            ("web", "web", true),
            ("web", "web2", false),
            ("web?", "web2", true),
            ("web?", "web", false),
            ("*.example.org", "a.b.example.org", true),
            ("*.example.org", "example.org", false),
            ("a*b*c", "a-b-b-c", true),
            ("*", "", true),
        ] {
            assert_eq!(
                matches(pattern.as_bytes(), text.as_bytes()),
                wanted,
                "{pattern} {text}"
            );
        }
    }
}
