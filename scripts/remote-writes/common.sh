# Общие помощники сценариев записи: пользователи, сравнение, подготовка
# загрузки так же, как это делает приложение.
#
#   . /helpers/common.sh
#
# Создаёт пользователей owner1 и deploy1 в общей группе shared и рабочий
# каталог $W. Итог сценариев — переменная failed (0 или 1).

failed=0
W=/work
mkdir -p "$W" && chmod 755 "$W"

if command -v useradd >/dev/null 2>&1; then
  groupadd shared && useradd -m owner1 && useradd -m deploy1 && usermod -aG shared deploy1 && usermod -aG shared owner1
else
  addgroup shared && adduser -D owner1 && adduser -D deploy1 && addgroup deploy1 shared && addgroup owner1 shared
fi >/dev/null 2>&1 || { echo "could not create test users"; exit 1; }

# sum FILE: sha256 файла
sum() { sha256sum <"$1" | { read -r h _; printf '%s' "$h"; }; }
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# bytes COUNT CHAR: COUNT одинаковых байтов
bytes() { head -c "$1" /dev/zero | tr '\0' "$2"; }
# leftovers DIR: сколько временных файлов и каталогов приложения осталось
leftovers() { ls -A "$1" | grep -c servmgrbox; }
# as USER COMMAND: выполнить команду от имени пользователя
as() { su "$1" -s /bin/sh -c "$2"; }

stage_count=0
# stage PARENT [USER]: закрытый каталог загрузки, как его создаёт приложение.
# Путь каталога в $up, путь загрузки в $upload.
stage() {
  stage_count=$((stage_count + 1))
  up="$1/.servmgrbox-$stage_count"
  upload="$up/upload.servmgrbox"
  # Приложение создаёт каталог одним вызовом mkdir с правами 700. У оболочки
  # такого вызова нет, поэтому лишние права снимаются следом через `go-rwx`: такой вызов,
  # в отличие от числового, не трогает унаследованный бит setgid.
  if [ -n "$2" ]; then
    as "$2" "mkdir '$up' && chmod go-rwx '$up'"
  else
    mkdir "$up" && chmod go-rwx "$up"
  fi
}
# fill TEXT [USER]: записать строку в загрузку
fill() {
  if [ -n "$2" ]; then
    as "$2" "umask 077; printf '%s\n' '$1' >'$upload'"
  else
    (umask 077; printf '%s\n' "$1" >"$upload")
  fi
}
