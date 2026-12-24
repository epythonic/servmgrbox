# Определяет службу systemd, через которую пришло это соединение.
#
# Не запускается сам: его текст стоит перед service_units.sh и
# service_details.sh и даёт им функцию access_unit.
#
# access_unit печатает имя службы (`ssh.service`, `sshd.service`, экземпляр
# `sshd@….service`) или ничего, если понять не удалось. Ничего не меняет:
# читает только /proc. Рассчитан на POSIX sh.
access_unit() {
  # От своего процесса вверх по родителям до первого, чья группа — служба:
  # процессы сеанса лежат в области сеанса, а породивший их sshd — в службе.
  access_pid=$$
  # Предел шагов: дерево процессов неглубоко, а обход не должен зависнуть.
  access_steps=0
  while [ "${access_pid:-0}" -gt 1 ] 2>/dev/null && [ "$access_steps" -lt 64 ]; do
    access_steps=$((access_steps + 1))
    # Вторая форма — первая версия cgroup.
    access_group=$(sed -n -e 's/^0:://p' -e 's/^[0-9]*:name=systemd://p' "${PROC_DIR:-/proc}/$access_pid/cgroup" 2>/dev/null | sed -n 1p)
    case "$access_group" in
      *.service) printf '%s\n' "${access_group##*/}"; return 0 ;;
    esac
    # Родитель — четвёртое поле; имя процесса во втором может содержать
    # пробелы и скобки, поэтому отсчёт идёт от последней скобки.
    access_pid=$(sed -n 's/^.*) [A-Za-z] \([0-9][0-9]*\) .*$/\1/p' "${PROC_DIR:-/proc}/$access_pid/stat" 2>/dev/null)
  done
  return 0
}
