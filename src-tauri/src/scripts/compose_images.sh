# На какие образы сейчас указывают их имена.
#
#   docker|podman NAME...
#
# Печатает по строке на имя: идентификатор образа или пустую строку, если
# такого образа нет. Код выхода не ноль — среда не ответила, и сказать об
# образах нечего. Ничего не меняет. Скрипт рассчитан на POSIX sh.
program=$1
shift
missing=
for name; do
  if id=$("$program" image inspect --format '{{.Id}}' -- "$name" 2>/dev/null); then
    printf '%s\n' "$id"
  else
    printf '\n'
    missing=1
  fi
done
# Отказ бывает и тогда, когда не отвечает сама среда: пропажей образа его
# называть нельзя.
[ -z "$missing" ] || "$program" ps -q >/dev/null
