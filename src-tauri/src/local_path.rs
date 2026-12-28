//! Путь на этом компьютере, как его пишет человек: домашняя папка в нём
//! названа знаком `~`.

use std::path::{is_separator, PathBuf};

/// Подставляет домашнюю папку вместо `~` в начале пути. Остальное не меняется
/// ни на байт: пробел на краю — часть имени. Чужая домашняя папка (`~name`) не
/// раскрывается, а без своей путь остаётся как есть.
pub(crate) fn expand_home(path: &str) -> PathBuf {
    let inside = path
        .strip_prefix('~')
        .filter(|rest| rest.is_empty() || rest.starts_with(is_separator));
    match (inside, dirs::home_dir()) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(is_separator)),
        _ => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Домашняя папка подставляется только вместо отдельного `~` в начале.
    #[test]
    fn only_a_leading_tilde_means_the_home_folder() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/"), home);
        assert_eq!(expand_home("~/.ssh/id"), home.join(".ssh/id"));
        assert_eq!(expand_home("~//etc"), home.join("etc"));
        assert_eq!(expand_home("~/notes "), home.join("notes "));
        for same in ["/etc/ssh", "~root/.ssh", "a/~/b", " ~/a", "/tmp/data ", ""] {
            assert_eq!(expand_home(same), PathBuf::from(same));
        }
        // Обратная черта разделяет имена только в Windows.
        let expected = if cfg!(windows) {
            home.join("a")
        } else {
            PathBuf::from("~\\a")
        };
        assert_eq!(expand_home("~\\a"), expected);
    }
}
