# Что работает в терминале этого же соединения SSH. Запускается вторым каналом:
# оболочка терминала — тоже дочерний процесс того sshd, который запустил этот
# скрипт, но у неё есть терминал. Ничего не меняет, root не нужен.
#
# Печатает одно слово и, если известно, имя программы:
#   idle            ждёт только оболочка
#   running ИМЯ     работает программа: на переднем плане, а если там оболочка —
#                   остановлена (Ctrl+Z) или в фоне. Остановленную закрытие
#                   терминала обрывает всегда, фоновую — только если оболочка
#                   передаёт ей свой сигнал: bash да, ash и dash нет.
#                   Запущенные через nohup не считаются
#   unknown         узнать не удалось: нет /proc, оболочка не найдена или их
#                   несколько
# Код выхода 0. Рассчитан на POSIX sh, работает на BusyBox и GNU.

# facts PID: читает процесс в переменные name, state, parent, group, tty и front
# (группа, которой сейчас принадлежит терминал). Имя программы стоит в скобках и
# может содержать пробелы и скобки.
facts() {
  { read -r line < "${PROC_DIR:-/proc}/$1/stat"; } 2>/dev/null || return 1
  name=${line#*(}
  name=${name%)*}
  # shellcheck disable=SC2086
  set -- ${line##*) }
  state=$1 parent=$2 group=$3 tty=$5 front=$6
}

# immune PID: не замечает ли процесс закрытия терминала (сигнал HUP, младший бит).
immune() {
  while read -r field value; do
    [ "$field" = SigIgn: ] || continue
    case $value in *[13579bdf]) return 0 ;; *) return 1 ;; esac
  done < "${PROC_DIR:-/proc}/$1/status"
  return 1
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
shell_tty=
for folder in "${PROC_DIR:-/proc}"/[0-9]*; do
  pid=${folder##*/}
  facts "$pid" || continue
  [ "$parent" = "$server" ] && [ "$tty" != 0 ] || continue
  [ -z "$shell" ] || { echo unknown; exit 0; }
  shell=$pid shell_name=$name shell_group=$group shell_front=$front shell_tty=$tty
done
[ -n "$shell" ] || { echo unknown; exit 0; }

if [ "$shell_front" = "$shell_group" ]; then
  # Оболочку могли заменить программой: `exec htop`.
  case $shell_name in
    sh | ash | bash | dash | zsh | fish | ksh* | mksh | csh | tcsh | busybox) ;;
    *) echo "running $shell_name"; exit 0 ;;
  esac
  # На Alpine оболочка зовётся sh, как и bash на других системах: отличает файл.
  case $(readlink "${PROC_DIR:-/proc}/$shell/exe" 2>/dev/null) in
    */busybox | */dash) spares_background=1 ;;
    *) spares_background= ;;
  esac
  for folder in "${PROC_DIR:-/proc}"/[0-9]*; do
    pid=${folder##*/}
    facts "$pid" && [ "$tty" = "$shell_tty" ] && [ "$group" != "$shell_group" ] || continue
    [ -z "$spares_background" ] || [ "$state" = T ] || continue
    immune "$pid" 2>/dev/null && continue
    echo "running $name"
    exit 0
  done
  echo idle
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
