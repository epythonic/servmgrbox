# План изменения пакетов: что поставится, обновится и удалится. Перед ним стоит
# package_common.sh. Ничего не меняет, root не нужен.
#
#   MARK KIND [NAME]    KIND — слово функции simulate
#
# Части вывода (метка MARK, см. script_output.rs):
#
#   code      код менеджера
#   lines     строки плана: `Inst`, `Remv` у APT, `Installing`, `Purging` у apk
#   known     есть, если пакет NAME знаком менеджеру
#   answer    весь ответ менеджера: по нему видно, кому нужен пакет
#   guard     «sshd ИМЯ», «shell ИМЯ», «sudo ИМЯ», «manager ИМЯ»,
#             «essential ИМЯ»: пакеты, без которых на сервер не попасть.
#             Знак «?» вместо имени — чей это файл, узнать не удалось
#   space     «download БАЙТЫ» и «free БАЙТЫ», если менеджер назвал размер
#
# Код выхода 0; 2 — такого изменения у менеджера нет.
mark=$1
kind=$2
name=$3
part() { printf '%s %s\n' "$mark" "$1"; }

# owner PATH: имя пакета, которому принадлежит файл; ничего, если он ничей
owner() {
  real=$(readlink -f "$1" 2>/dev/null)
  # После слияния /bin и /usr/bin база dpkg помнит прежний путь файла.
  for path in "$1" "$real" "${real#/usr}" "/usr$real"; do
    [ -n "$path" ] || continue
    case $manager in
      apt) found=$(dpkg-query -S "$path" 2>/dev/null | sed -n '/^diversion /d; s/[,:].*//p' | head -n 1) ;;
      apk) found=$(FILE=$path awk '
        /^P:/ { name = substr($0, 3) }
        /^F:/ { dir = substr($0, 3) }
        /^R:/ { if ("/" dir "/" substr($0, 3) == ENVIRON["FILE"]) { print name; exit } }
      ' "$apk_base/installed") ;;
    esac
    [ -z "$found" ] || { echo "$found"; return; }
  done
}
# keep WORD PATH: назвать пакет, которому принадлежит нужный файл
keep() {
  found=$(owner "$2")
  echo "$1 ${found:-?}"
}
# servers: программы, через которые пришло это соединение: предки этого
# процесса, у которых имя SSH-сервера. В Alpine sshd с поддержкой PAM — это
# другая программа из другого пакета, `sshd.pam`
servers() {
  pid=$$
  steps=0
  while [ "${pid:-0}" -gt 1 ] 2>/dev/null && [ "$steps" -lt 64 ]; do
    steps=$((steps + 1))
    # Имя процесса может содержать пробелы и скобки, поэтому родитель
    # отсчитывается от последней скобки.
    pid=$(sed -n 's/^.*) [A-Za-z] \([0-9][0-9]*\) .*$/\1/p' "/proc/$pid/stat" 2>/dev/null)
    program=$(cat "/proc/${pid:-0}/comm" 2>/dev/null)
    case $program in
      sshd | sshd.* | dropbear | tinysshd) echo "$program" ;;
    esac
  done
}

# Имена пакетов пробелов не содержат.
if [ "$manager-$kind" = apt-upgrade-security ]; then
  fixable=$(safe_fixes)
  code=$?
  if [ "$code" -eq 0 ]; then answer=$(simulate "$kind" $fixable 2>&1); code=$?; else answer=$fixable; fi
else
  answer=$(simulate "$kind" "$name" 2>&1)
  code=$?
fi
[ "$code" -ne 2 ] || { printf '%s\n' "$answer" >&2; exit 2; }
part code
echo "$code"
part lines
printf '%s\n' "$answer" | plan_lines
if [ -n "$name" ]; then
  case $manager in
    apt) seen=$(apt-cache show --no-all-versions -- "$name" 2>/dev/null) ;;
    apk) seen=$(apk search -x -- "$name" 2>/dev/null) ;;
  esac
  if [ -n "$seen" ]; then part known; fi
fi
part answer
printf '%s\n' "$answer" | tail -n 200

part guard
found=$(servers | sort -u)
for word in ${found:-sshd}; do
  path=$(command -v "$word")
  if [ -n "$path" ]; then keep sshd "$path"; else echo "sshd ?"; fi
done
keep shell "${SHELL:-/bin/sh}"
if [ "$(id -u)" -ne 0 ] && has sudo; then keep sudo "$(command -v sudo)"; fi
case $manager in
  apt)
    echo "manager apt"
    echo "manager dpkg"
    dpkg-query -W -f='${Package} ${Essential} ${Protected}\n' 2>/dev/null | awk '$2 == "yes" || $3 == "yes" { print "essential", $1 }'
    ;;
  apk)
    echo "manager apk-tools"
    for word in alpine-baselayout busybox musl; do echo "essential $word"; done
    ;;
esac

# Размер загрузки называет только APT; скачанное раньше в него не входит.
if [ "$manager" = apt ] && [ "$code" -eq 0 ]; then
  case $kind in
    install) set -- install -- "$name" ;;
    upgrade) set -- install --only-upgrade -- "$name" ;;
    upgrade-all) set -- --with-new-pkgs upgrade ;;
    upgrade-security) set -- install --only-upgrade -- $fixable ;;
    *) set -- ;;
  esac
  if [ $# -gt 0 ]; then
    part space
    # Строка: 'адрес' файл размер сумма. Местные репозитории ничего не качают.
    apt-get -y --print-uris "$@" 2>/dev/null | awk -v q="'" 'index($1, q) == 1 && $1 !~ /^.file:/ { sum += $3 } END { printf "download %.0f\n", sum }'
    df -Pk /var/cache/apt/archives 2>/dev/null | awk 'NR == 2 { printf "free %.0f\n", $4 * 1024 }'
  fi
fi
exit 0
