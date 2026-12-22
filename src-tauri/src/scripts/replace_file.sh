# Заменяет файл на сервере новым содержимым, которое уже загружено.
#
#   sh -s -- TARGET TEMP EXPECT VERIFY MODE
#
#   TARGET  заменяемый файл: настоящий путь, не символическая ссылка
#   TEMP    загруженное новое содержимое, доступное только владельцу
#   EXPECT  sha256, который TARGET должен иметь сейчас, или "any" без проверки
#   VERIFY  "sha256:<hex>" или "size:<bytes>": каким должен быть TEMP
#   MODE    "auto" или "inplace", когда TEMP лежит не в каталоге TARGET
#
# Код возврата. При успехе в stdout ещё печатается "replaced" или "inplace";
# код 0 без этого слова значит, что скрипт не выполнялся.
#   0   записано
#   10  TARGET не тот, что указан в EXPECT; в stdout его sha256 или "missing"
#   11  нет нужной программы; ничего не изменено
#   12  TEMP загружен не полностью; ничего не изменено
#   13  не удалось сделать копию; ничего не изменено
#   14  запись не удалась, TARGET восстановлен; копия оставлена, путь в stdout
#   15  запись не удалась, восстановление тоже; путь к копии в stdout
#   16  в этот TARGET писать нельзя; ничего не изменено
#
# Тело скрипта — одна функция, вызванная в последней строке: обрезанный при
# передаче скрипт даёт синтаксическую ошибку и ничего не делает.

main() {
  target=$1
  temp=$2
  expect=$3
  verify=$4
  mode=$5
  backup="$temp.bak"

  for tool in sha256sum stat mv cp cat chmod chown rm ls; do
    command -v "$tool" >/dev/null 2>&1 || {
      echo "The server has no $tool command" >&2
      exit 11
    }
  done

  sum_of() {
    sum_line=$(sha256sum <"$1") || return 1
    printf '%s' "${sum_line%% *}"
  }

  stop() {
    rm -f "$temp"
    exit "$1"
  }

  has_acl() {
    case "$(ls -ld "$1" 2>/dev/null)" in
      ??????????+*) return 0 ;;
    esac
    if command -v getfacl >/dev/null 2>&1; then
      [ -n "$(getfacl -sp "$1" 2>/dev/null)" ] && return 0
    fi
    return 1
  }

  [ -f "$temp" ] && [ ! -L "$temp" ] || {
    echo "The uploaded copy is missing" >&2
    exit 12
  }

  case "$verify" in
    sha256:*)
      temp_sum=$(sum_of "$temp") || stop 12
      [ "$temp_sum" = "${verify#sha256:}" ] || {
        echo "The uploaded copy is incomplete" >&2
        stop 12
      }
      ;;
    size:*)
      [ "$(stat -c %s "$temp" 2>/dev/null)" = "${verify#size:}" ] || {
        echo "The uploaded copy is incomplete" >&2
        stop 12
      }
      ;;
    *) stop 12 ;;
  esac

  if [ -L "$target" ]; then
    echo "The target is a symbolic link" >&2
    stop 16
  fi
  if [ ! -e "$target" ]; then
    if [ "$expect" = any ] && [ "$mode" = auto ]; then
      mv -f "$temp" "$target" || stop 16
      echo replaced
      exit 0
    fi
    echo missing
    stop 10
  fi
  [ -f "$target" ] || {
    echo "The target is not a regular file" >&2
    stop 16
  }

  target_sum=
  if [ "$expect" != any ]; then
    target_sum=$(sum_of "$target") || stop 16
    [ "$target_sum" = "$expect" ] || {
      echo "$target_sum"
      stop 10
    }
  fi

  inplace=no
  [ "$mode" = auto ] || inplace=yes

  if [ "$inplace" = no ]; then
    props=$(stat -c '%u:%g:%a' "$target") || stop 16
    [ "$(stat -c %h "$target")" = 1 ] || inplace=yes
    has_acl "$target" && inplace=yes
  fi

  if [ "$inplace" = no ]; then
    chown "${props%:*}" "$temp" 2>/dev/null
    chmod "${props##*:}" "$temp" 2>/dev/null
    [ "$(stat -c '%u:%g:%a' "$temp" 2>/dev/null)" = "$props" ] || inplace=yes
  fi

  if [ "$inplace" = no ]; then
    label=$(stat -c %C "$target" 2>/dev/null) || label=
    if [ -n "$label" ] && [ "$(stat -c %C "$temp" 2>/dev/null)" != "$label" ]; then
      chcon --reference="$target" "$temp" 2>/dev/null
      [ "$(stat -c %C "$temp" 2>/dev/null)" = "$label" ] || inplace=yes
    fi
  fi

  if [ "$inplace" = no ]; then
    if mv -f "$temp" "$target" 2>/dev/null; then
      echo replaced
      exit 0
    fi
    [ -f "$temp" ] || {
      echo "The uploaded copy disappeared while replacing the file" >&2
      exit 16
    }
  fi

  # Запись в тот же файл сохраняет владельца, права, ссылки, ACL и метку.
  # Она не атомарна, поэтому прежнее содержимое сначала копируется и сверяется.
  [ -w "$target" ] || {
    echo "This file cannot be written by the connected user" >&2
    stop 16
  }
  chmod 600 "$temp" 2>/dev/null
  [ -n "$target_sum" ] || target_sum=$(sum_of "$target") || stop 16
  [ -n "$temp_sum" ] || temp_sum=$(sum_of "$temp") || stop 12

  (umask 077 && cp "$target" "$backup") 2>/dev/null &&
    [ "$(sum_of "$backup")" = "$target_sum" ] || {
    rm -f "$backup"
    echo "Could not save a backup copy next to the upload" >&2
    stop 13
  }

  cat "$temp" >"$target" 2>/dev/null
  if [ "$(sum_of "$target")" = "$temp_sum" ]; then
    rm -f "$backup" "$temp"
    echo inplace
    exit 0
  fi

  if [ "$(sum_of "$target")" = "$target_sum" ]; then
    rm -f "$backup"
    echo "The file could not be written" >&2
    stop 16
  fi

  cat "$backup" >"$target" 2>/dev/null
  if [ "$(sum_of "$target")" = "$target_sum" ]; then
    echo "$backup"
    stop 14
  fi
  echo "$backup"
  stop 15
}

main "$@"
