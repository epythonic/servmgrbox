# Что работает в терминале этого же соединения SSH. Запускается вторым каналом:
# оболочка терминала — тоже дочерний процесс того sshd, который запустил этот
# скрипт, но у неё есть терминал. Ничего не меняет, root не нужен.
#
# Печатает одно слово и, если известно, имя программы:
#   idle            ждёт только оболочка
#   running ИМЯ     на переднем плане работает программа
#   unknown         узнать не удалось: нет /proc, оболочка не найдена или их
#                   несколько
# Код выхода 0. Рассчитан на POSIX sh, работает на BusyBox и GNU.

# facts PID: читает процесс в переменные name, parent, group, tty и front
# (группа, которой сейчас принадлежит терминал). Имя программы стоит в скобках и
# может содержать пробелы и скобки.
facts() {
  { read -r line < "${PROC_DIR:-/proc}/$1/stat"; } 2>/dev/null || return 1
  name=${line#*(}
  name=${name%)*}
  # shellcheck disable=SC2086
  set -- ${line##*) }
  parent=$2 group=$3 tty=$5 front=$6
}

# Предок этого скрипта, которому принадлежит соединение.
server=
pid=$$
steps=0
while [ "$steps" -lt 8 ] && facts "$pid"; do
  case $name in sshd* | dropbear* | tinysshd*) server=$pid; break ;; esac
  pid=$parent
  steps=$((steps + 1))
done
[ -n "$server" ] || { echo unknown; exit 0; }

shell=
for folder in "${PROC_DIR:-/proc}"/[0-9]*; do
  pid=${folder##*/}
  facts "$pid" || continue
  [ "$parent" = "$server" ] && [ "$tty" != 0 ] || continue
  [ -z "$shell" ] || { echo unknown; exit 0; }
  shell=$pid shell_name=$name shell_group=$group shell_front=$front
done
[ -n "$shell" ] || { echo unknown; exit 0; }

if [ "$shell_front" = "$shell_group" ]; then
  # Оболочку могли заменить программой: `exec htop`.
  case $shell_name in
    sh | ash | bash | dash | zsh | fish | ksh* | mksh | csh | tcsh | busybox) echo idle ;;
    *) echo "running $shell_name" ;;
  esac
  exit 0
fi
# Первый в группе мог уже закончиться: `sleep 1 | cat`.
if facts "$shell_front"; then echo "running $name"; exit 0; fi
for folder in "${PROC_DIR:-/proc}"/[0-9]*; do
  facts "${folder##*/}" && [ "$group" = "$shell_front" ] || continue
  echo "running $name"
  exit 0
done
echo running
exit 0
