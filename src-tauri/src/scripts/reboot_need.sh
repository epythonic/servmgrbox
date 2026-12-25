# По чему видно, что серверу нужна перезагрузка. Решает не скрипт, а
# reboot_need.rs: здесь только факты.
#
# Не запускается сам: его текст стоит перед package_state.sh и power_state.sh,
# у которых есть функция part. Ничего не меняет, root не нужен.
#
# reboot_need печатает части:
#
#   kernel-running    версия работающего ядра
#   kernel-shared     есть в контейнере: ядро там чужое
#   kernel-modules    имена папок в /lib/modules
#   kernel-files      версии ядер, файлы которых лежат в /boot
#   reboot-flag       есть, если сервер отметил, что нужна перезагрузка; строки —
#                     пакеты, которые её просят
#   reboot-tool       код needs-restarting -r, если такая программа есть
#
# FAKE_ROOT — корень для сценариев, на сервере он пуст.
reboot_need() {
  part kernel-running
  uname -r
  for sign in /run/systemd/container /run/.containerenv /.dockerenv; do
    if [ -e "${FAKE_ROOT:-}$sign" ]; then part kernel-shared; break; fi
  done
  part kernel-modules
  ls "${FAKE_ROOT:-}/lib/modules" 2>/dev/null
  part kernel-files
  for file in "${FAKE_ROOT:-}"/boot/vmlinuz-*; do
    if [ -e "$file" ]; then echo "${file##*/vmlinuz-}"; fi
  done
  if [ -e "${FAKE_ROOT:-}/run/reboot-required" ] || [ -e "${FAKE_ROOT:-}/var/run/reboot-required" ]; then
    part reboot-flag
    { cat "${FAKE_ROOT:-}/run/reboot-required.pkgs" || cat "${FAKE_ROOT:-}/var/run/reboot-required.pkgs"; } 2>/dev/null | sort -u | head -n 50
  fi
  if command -v needs-restarting >/dev/null 2>&1; then
    timeout 10 needs-restarting -r >/dev/null 2>&1
    code=$?
    part reboot-tool
    echo "$code"
  fi
}
