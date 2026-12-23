# Проверка: хватает ли пользователю прав, чтобы работать с проектом Compose.
#
#   FILE    файл проекта на сервере
#
# Читает файлы проекта (`config`) и обращается к службе (`ps`); в проекте
# ничего не меняет. Вывод Compose отбрасывается, ошибки идут в stderr.
#
# Коды выхода: 0 прав хватает; 43 файла проекта нет; 44 файл проекта закрыт для
# этого пользователя; 1 ошибка Compose (причина в stderr); 127 Compose нет.
# Скрипт рассчитан на POSIX sh, BusyBox и GNU coreutils.
file=$1

if [ ! -r "$file" ]; then
  [ ! -e "$file" ] || exit 44
  # Файла не видно: либо его нет, либо закрыт каталог на пути к нему. Решает
  # ближайший каталог, который пользователь видит.
  dir=$file
  while [ ! -e "$dir" ]; do
    case $dir in
      */*) dir=${dir%/*}; [ -n "$dir" ] || dir=/ ;;
      *) dir=. ;;
    esac
  done
  if [ -x "$dir" ]; then exit 43; else exit 44; fi
fi

# Порядок программ тот же, что у compose_command в compose.rs.
if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  compose() { docker compose -f "$file" "$@"; }
elif command -v docker-compose >/dev/null 2>&1; then
  compose() { docker-compose -f "$file" "$@"; }
elif command -v podman-compose >/dev/null 2>&1; then
  compose() { podman-compose -f "$file" "$@"; }
else
  echo 'Docker Compose is unavailable' >&2
  exit 127
fi

# Скрипт сам читается из stdin, поэтому программам он не отдаётся.
compose config </dev/null >/dev/null || exit 1
compose ps </dev/null >/dev/null || exit 1
exit 0
