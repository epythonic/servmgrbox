//! Раздел «Обновления безопасности»: старый экран, сводка об обновлениях.

use crate::models::*;
use crate::ssh::{command_error, with_client, LONG_COMMAND_TIMEOUT, MAX_LOG_OUTPUT_BYTES};
use crate::storage::Store;

const SECURITY_SCRIPT: &str = r#"
updates=0
security=0
container_update=0
package_supported=0
last=
lines=

if command -v apt-get >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C apt list --upgradable 2>/dev/null | sed '1d')
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  security=$(printf '%s\n' "$lines" | grep -Eic 'security|ubuntu.*-security' || true)
  last=$(stat -c %y /var/lib/apt/periodic/update-success-stamp 2>/dev/null || stat -c %y /var/lib/apt/lists 2>/dev/null || true)
elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
  package_supported=1
  if command -v dnf >/dev/null 2>&1; then manager=dnf; else manager=yum; fi
  lines=$(LC_ALL=C "$manager" -q check-update 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF >= 3 && $1 !~ /^Last/ {n++} END {print n+0}')
  security=$(LC_ALL=C "$manager" -q updateinfo list security updates 2>/dev/null | awk 'NF >= 3 {n++} END {print n+0}')
  last=$(stat -c %y "/var/cache/$manager" 2>/dev/null || true)
elif command -v zypper >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C zypper --non-interactive list-updates 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk -F '|' '$1 ~ /^[[:space:]]*v[[:space:]]*$/ {n++} END {print n+0}')
  security=$(LC_ALL=C zypper --non-interactive list-patches --category security 2>/dev/null | awk -F '|' '$1 ~ /^[[:space:]]*needed[[:space:]]*$/ {n++} END {print n+0}')
  last=$(stat -c %y /var/cache/zypp 2>/dev/null || true)
elif command -v pacman >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C pacman -Qu 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  last=$(stat -c %y /var/lib/pacman/sync 2>/dev/null || true)
elif command -v apk >/dev/null 2>&1; then
  package_supported=1
  lines=$(LC_ALL=C apk version -l '<' 2>/dev/null || true)
  updates=$(printf '%s\n' "$lines" | awk 'NF {n++} END {print n+0}')
  if apk audit --help >/dev/null 2>&1; then security=$(LC_ALL=C apk audit 2>/dev/null | awk 'NF {n++} END {print n+0}'); fi
  last=$(stat -c %y /var/cache/apk 2>/dev/null || true)
fi

printf '%s\n' "$lines" | grep -Eiq '^(docker|containerd|podman)' && container_update=1
reboot=0
if [ -e /var/run/reboot-required ]; then reboot=1
elif command -v needs-restarting >/dev/null 2>&1; then needs-restarting -r >/dev/null 2>&1 || reboot=1
fi
printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$updates" "$security" "$reboot" "$(uname -r 2>/dev/null || printf unknown)" "$last" "$container_update" "$package_supported"
(docker --version 2>/dev/null || podman --version 2>/dev/null || true)
"#;

pub fn security(
    store: &Store,
    server_id: &str,
    operation_id: Option<&str>,
) -> Result<SecuritySnapshot, String> {
    with_client(store, server_id, operation_id, |client, _| {
        // Проверка обновлений (`dnf check-update`, `apt list --upgradable`)
        // может долго ничего не выводить, поэтому таймаут простоя увеличен.
        let output = client.exec_bounded_with_timeout(
            SECURITY_SCRIPT,
            MAX_LOG_OUTPUT_BYTES,
            LONG_COMMAND_TIMEOUT,
        )?;
        if output.exit_code != 0 {
            return Err(command_error(&output));
        }
        let mut lines = output.stdout.lines();
        let fields = lines
            .next()
            .unwrap_or_default()
            .split('\t')
            .collect::<Vec<_>>();
        Ok(SecuritySnapshot {
            updates: fields.first().and_then(|v| v.parse().ok()).unwrap_or(0),
            security_updates: fields.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
            reboot_required: fields.get(2) == Some(&"1"),
            kernel_version: fields.get(3).unwrap_or(&"unknown").to_string(),
            last_package_update: fields
                .get(4)
                .filter(|v| !v.trim().is_empty())
                .map(|v| v.to_string()),
            container_version: lines
                .next()
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string),
            container_update_available: fields.get(5) == Some(&"1"),
            package_updates_available: fields.get(6) == Some(&"1"),
        })
    })
}
