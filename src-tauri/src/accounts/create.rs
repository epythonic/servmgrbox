//! Создание пользователя.

use super::*;

/// Создаёт пользователя и, если задан, сразу ставит ему пароль. Пароль идёт
/// через stdin. Если пароль поставить не удалось, пользователь остаётся.
pub fn create_user(
    store: &Store,
    server_id: &str,
    input: &UserCreateInput,
    operation_id: Option<&str>,
) -> Result<(), String> {
    validate_account_name(&input.name, "username")?;
    for group in &input.groups {
        validate_account_name(group, "group")?;
    }
    let mut useradd = "useradd -m".to_string();
    let mut adduser = "adduser -D".to_string();
    if let Some(home) = input.home.as_deref().filter(|v| !v.trim().is_empty()) {
        useradd.push_str(&format!(" -d {}", quote_shell(home)));
        adduser.push_str(&format!(" -h {}", quote_shell(home)));
    }
    if let Some(shell) = input.shell.as_deref().filter(|v| !v.trim().is_empty()) {
        useradd.push_str(&format!(" -s {}", quote_shell(shell)));
        adduser.push_str(&format!(" -s {}", quote_shell(shell)));
    }
    if !input.groups.is_empty() {
        useradd.push_str(&format!(" -G {}", quote_shell(&input.groups.join(","))));
    }
    useradd.push_str(&format!(" {}", quote_shell(&input.name)));
    adduser.push_str(&format!(" {}", quote_shell(&input.name)));
    for group in &input.groups {
        adduser.push_str(&format!(
            " && addgroup {} {}",
            quote_shell(&input.name),
            quote_shell(group)
        ));
    }
    let command = format!(
        "if command -v useradd >/dev/null 2>&1; then {useradd}; elif [ -e /etc/alpine-release ] && command -v adduser >/dev/null 2>&1 && command -v addgroup >/dev/null 2>&1; then {adduser}; else echo 'User creation requires shadow-utils/useradd or Alpine BusyBox adduser/addgroup' >&2; exit 69; fi"
    );
    with_client(store, server_id, operation_id, |client, profile| {
        execute_privileged(client, profile, store, &command)?;
        if let Some(password) = input.password.as_deref().filter(|v| !v.is_empty()) {
            let password_input = Zeroizing::new(format!("{}:{}\n", input.name, password));
            execute_privileged_with_input(
                client,
                profile,
                store,
                "if command -v chpasswd >/dev/null 2>&1; then chpasswd; else echo 'Password changes require chpasswd, which is not installed on this server' >&2; exit 69; fi",
                password_input.as_bytes(),
            )?;
        }
        Ok(())
    })
}
