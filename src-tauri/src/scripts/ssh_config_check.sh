# Запустится ли сервер SSH со своими настройками. Нужен root: без него sshd не
# видит ключей хоста и отвечает отказом на верные настройки.
#
# Печатает слово и, для неверных настроек, строки самого sshd:
#
#   valid     sshd принимает настройки
#   invalid   с ними он не запустится
#   unknown   проверить нечем: соединение обслуживает не OpenSSH
#
# Код выхода всегда 0. Ничего не меняет. Рассчитан на POSIX sh, BusyBox и GNU.
LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH

# listener: номер процесса sshd, который слушает порт этого соединения, —
# самый дальний предок с таким именем. Ничего, если соединение пришло не через
# sshd.
listener() {
  pid=$$
  found=
  steps=0
  while [ "${pid:-0}" -ge 1 ] 2>/dev/null && [ "$steps" -lt 64 ]; do
    steps=$((steps + 1))
    case "$(cat "/proc/$pid/comm" 2>/dev/null)" in sshd*) found=$pid ;; esac
    # Имя процесса может содержать пробелы и скобки: отсчёт от последней.
    pid=$(sed -n 's/^.*) [A-Za-z] \([0-9][0-9]*\) .*$/\1/p' "/proc/$pid/stat" 2>/dev/null)
  done
  [ -z "$found" ] || echo "$found"
}

# settings PID: файл настроек, с которым запущен этот sshd; ничего, если обычный.
# sshd показывает свои параметры в заголовке процесса.
settings() {
  tr '\0' ' ' <"/proc/$1/cmdline" 2>/dev/null | sed -n 's/^.* -f *\([^ ][^ ]*\).*$/\1/p'
}

server=$(listener)
if [ -z "$server" ] || ! program=$(command -v sshd); then
  echo unknown
  exit 0
fi
file=$(settings "$server")
if complaint=$("$program" -t ${file:+-f "$file"} 2>&1); then
  echo valid
else
  case $complaint in
    # Каталог создаёт сама служба при запуске: настройки тут ни при чём.
    *'Missing privilege separation directory'*) echo unknown ;;
    *) printf 'invalid\n%s\n' "$complaint" ;;
  esac
fi
exit 0
