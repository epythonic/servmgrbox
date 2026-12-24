# Заменяет файл на сервере новым содержимым, которое уже загружено.
#
#   sh -s -- TARGET DIR EXPECT VERIFY MODE NEWMODE
#
#   TARGET  заменяемый файл: настоящий путь, не символическая ссылка
#   DIR     закрытый каталог (права 700, владелец — подключённый пользователь),
#           в котором лежит загрузка под именем upload.servmgrbox
#   EXPECT  sha256, который TARGET должен иметь сейчас; "any" без проверки;
#           "absent", если TARGET быть не должно и его нужно создать
#   VERIFY  "sha256:<hex>" или "size:<bytes>": какой должна быть загрузка
#   MODE    "auto" или "inplace", когда DIR лежит не в каталоге TARGET
#   NEWMODE права для файла, которого раньше не было, например 644
#
# Код возврата. При успехе в stdout ещё печатается "replaced" или "inplace";
# код 0 без этого слова значит, что скрипт не выполнялся.
#   0   записано
#   10  TARGET не тот, что указан в EXPECT; в stdout его sha256, "missing"
#       или "exists" (при EXPECT "absent" файл уже есть)
#   11  нет нужной программы; ничего не изменено
#   12  загрузка не дошла целиком или DIR не тот; ничего не изменено
#   13  не удалось сделать копию; ничего не изменено
#   14  запись не удалась, TARGET восстановлен; копия оставлена, путь в stdout
#   15  запись не удалась, восстановление тоже; путь к копии в stdout
#   16  в этот TARGET писать нельзя; ничего не изменено
#
# Защита от подмены. Каталогом TARGET может управлять другой пользователь
# сервера, а скрипт часто выполняется от root. Поэтому:
#   - загрузка и копия лежат в DIR, куда посторонний попасть не может; скрипт
#     делает cd в DIR, проверяет, что это его закрытый каталог, и дальше
#     обращается к ним только по относительным именам;
#   - TARGET открывается один раз в дескриптор 3, и все чтения и запись в тот
#     же файл идут через /proc/$$/fd/3, то есть в тот же inode, что бы ни
#     оказалось по пути TARGET позже;
#   - подмена делается через mv -T: rename заменяет запись каталога и не идёт
#     по ссылке.
#
# Тело скрипта — одна функция, вызванная в последней строке: обрезанный при
# передаче скрипт даёт синтаксическую ошибку и ничего не делает.

main() {
  target=$1
  dir=$2
  expect=$3
  verify=$4
  mode=$5
  newmode=$6
  upload=./upload.servmgrbox
  backup=./backup.servmgrbox
  backup_path="$dir/backup.servmgrbox"

  cd "$dir" 2>/dev/null || {
    echo "The upload directory is missing" >&2
    exit 12
  }

  # Убирает загрузку и закрытый каталог и завершает скрипт.
  leave() {
    rm -f "$upload" 2>/dev/null
    cd / 2>/dev/null
    rmdir "$dir" 2>/dev/null
    exit "$1"
  }

  # Завершает скрипт, оставляя копию прежнего содержимого в каталоге.
  leave_with_backup() {
    rm -f "$upload" 2>/dev/null
    exit "$1"
  }

  for tool in sha256sum stat mv cp cat chmod chown rm rmdir ls id ln; do
    command -v "$tool" >/dev/null 2>&1 || {
      echo "The server has no $tool command" >&2
      leave 11
    }
  done

  me=$(id -u)
  # Каталог внутри каталога с битом setgid наследует этот бит и группу; так
  # и новый файл получит группу каталога, как при обычном создании.
  case "$(stat -c '%u:%a' . 2>/dev/null)" in
    "$me:700" | "$me:2700") ;;
    *)
      # Каталог не наш: его подменили. Ничего в нём не трогаем.
      echo "The upload directory is not private" >&2
      exit 12
      ;;
  esac

  # sha256 файла в шестнадцатеричном виде; ошибка, если файл не прочитать.
  sum_of() {
    sum_line=$(sha256sum <"$1") || return 1
    printf '%s' "${sum_line%% *}"
  }

  # Есть ли у файла ACL сверх обычных прав. Без getfacl и без знака "+" в
  # выводе ls узнать это нечем, тогда считается, что ACL нет.
  has_acl() {
    case "$(ls -ldL "$1" 2>/dev/null)" in
      ??????????+*) return 0 ;;
    esac
    if command -v getfacl >/dev/null 2>&1; then
      [ -n "$(getfacl -sp "$1" 2>/dev/null)" ] && return 0
    fi
    return 1
  }

  [ -f "$upload" ] && [ ! -L "$upload" ] || {
    echo "The uploaded copy is missing" >&2
    leave 12
  }

  temp_sum=
  case "$verify" in
    sha256:*)
      temp_sum=$(sum_of "$upload") || leave 12
      [ "$temp_sum" = "${verify#sha256:}" ] || {
        echo "The uploaded copy is incomplete" >&2
        leave 12
      }
      ;;
    size:*)
      [ "$(stat -c %s "$upload" 2>/dev/null)" = "${verify#size:}" ] || {
        echo "The uploaded copy is incomplete" >&2
        leave 12
      }
      ;;
    *) leave 12 ;;
  esac

  # Права нового файла выставляются здесь, по относительному имени внутри
  # закрытого каталога: по пути их мог бы перенаправить владелец каталога.
  new_rights() {
    case "$newmode" in
      [0-7][0-7][0-7]) chmod "$newmode" "$upload" 2>/dev/null || leave 16 ;;
      *)
        echo "No permissions were given for the new file" >&2
        leave 16
        ;;
    esac
  }

  # Создаёт целевой файл копированием загрузки и завершает скрипт. Нужна,
  # когда загрузка лежит не в каталоге цели (в него нельзя писать или в нём
  # нельзя сделать закрытый каталог) и жёсткой ссылкой файл не создать.
  # Оболочка с set -C открывает файл только если его нет и не идёт по
  # ссылке; права задаёт umask в момент создания, а не chmod по пути.
  create_by_copy() {
    case "$newmode" in
      [0-7][0-7][0-7]) ;;
      *) leave 16 ;;
    esac
    [ -n "$temp_sum" ] || temp_sum=$(sum_of "$upload") || leave 12
    if (
      umask "$(printf '%03o' $((0777 & ~0$newmode)))"
      set -C
      cat "$upload" >"$target"
    ) 2>/dev/null; then
      if [ "$(sum_of "$target")" = "$temp_sum" ]; then
        echo replaced
        leave 0
      fi
      # Запись оборвалась: недописанный файл наш, его некому было читать.
      rm -f "$target"
      echo "The file could not be written whole" >&2
      leave 16
    fi
    if [ -e "$target" ] || [ -L "$target" ]; then
      echo exists
      leave 10
    fi
    echo "The file could not be created" >&2
    leave 16
  }

  if [ "$expect" = absent ]; then
    if [ -e "$target" ] || [ -L "$target" ]; then
      echo exists
      leave 10
    fi
    [ "$mode" = auto ] || create_by_copy
    new_rights
    # Жёсткая ссылка не заменяет существующий файл: если он появился за это
    # время, ln откажет. -T не даёт положить файл внутрь каталога или пойти
    # по ссылке, оказавшейся на месте цели.
    if ln -T "$upload" "$target" 2>/dev/null; then
      echo replaced
      leave 0
    fi
    if [ -e "$target" ] || [ -L "$target" ]; then
      echo exists
      leave 10
    fi
    # Файловая система без жёстких ссылок: остаётся переименование. Оно
    # заменило бы файл, появившийся в это мгновение, но другого способа нет.
    mv -fT "$upload" "$target" 2>/dev/null || {
      echo "The file could not be created" >&2
      leave 16
    }
    echo replaced
    leave 0
  fi

  if [ -L "$target" ]; then
    echo "The target is a symbolic link" >&2
    leave 16
  fi
  if [ ! -e "$target" ]; then
    if [ "$expect" = any ]; then
      # Замена разрешена, а файла нет: он создаётся. Появившийся в это
      # мгновение файл create_by_copy не заменит и сообщит exists.
      [ "$mode" = auto ] || create_by_copy
      new_rights
      mv -fT "$upload" "$target" 2>/dev/null || leave 16
      echo replaced
      leave 0
    fi
    echo missing
    leave 10
  fi
  [ -f "$target" ] && [ -r "$target" ] || {
    echo "The target is not a regular file that the connected user can read" >&2
    leave 16
  }

  # Закрепляем TARGET за дескриптором. `command` нужен, чтобы неудачное
  # открытие не завершило оболочку.
  command exec 3<"$target" || {
    echo "The target could not be opened" >&2
    leave 16
  }
  pin=$target
  pinned=no
  # /proc может отсутствовать или не давать доступа к своим дескрипторам
  # (например, если оболочка запущена из setuid-программы). Тогда файл не
  # закреплён, и ниже действуют более строгие правила.
  fd_id=$(stat -Lc '%d:%i' "/proc/$$/fd/3" 2>/dev/null) || fd_id=
  if [ -n "$fd_id" ]; then
    pin="/proc/$$/fd/3"
    pinned=yes
    # Путь должен называть именно открытый файл, а не ссылку на него.
    [ ! -L "$target" ] && [ -f "$pin" ] &&
      [ "$(stat -c '%d:%i' "$target" 2>/dev/null)" = "$fd_id" ] || {
      echo "The target changed while it was being opened" >&2
      leave 16
    }
  fi

  target_sum=
  if [ "$expect" != any ]; then
    target_sum=$(sum_of "$pin") || leave 16
    [ "$target_sum" = "$expect" ] || {
      echo "$target_sum"
      leave 10
    }
  fi

  props=$(stat -Lc '%u:%g:%a' "$pin") || leave 16
  owner=${props%%:*}
  rights=${props##*:}

  # Биты setuid и setgid: запись их сбрасывает.
  special=no
  case "$rights" in
    [2-7]???) special=yes ;;
  esac

  # getcap не читает файл через /proc, поэтому здесь путь. Это проверка для
  # пользователя, а не защита: подмена пути её не обходит во вред.
  if command -v getcap >/dev/null 2>&1 && [ -n "$(getcap "$target" 2>/dev/null)" ]; then
    echo "This file has file capabilities, and saving it would remove them" >&2
    leave 16
  fi

  inplace=no
  [ "$mode" = auto ] || inplace=yes

  if [ "$inplace" = no ]; then
    [ "$(stat -Lc %h "$pin")" = 1 ] || inplace=yes
    has_acl "$pin" && inplace=yes
  fi

  if [ "$inplace" = no ]; then
    # Загрузка могла унаследовать ACL по умолчанию от каталога: с ним файл
    # стал бы доступен тем, у кого доступа не было.
    if has_acl "$upload" && command -v setfacl >/dev/null 2>&1; then
      setfacl -b "$upload" 2>/dev/null
    fi
    chown "${props%:*}" "$upload" 2>/dev/null
    chmod "$rights" "$upload" 2>/dev/null
    [ "$(stat -c '%u:%g:%a' "$upload" 2>/dev/null)" = "$props" ] || inplace=yes
    has_acl "$upload" && inplace=yes
  fi

  if [ "$inplace" = no ]; then
    label=$(stat -Lc %C "$pin" 2>/dev/null) || label=
    if [ -n "$label" ] && [ "$(stat -c %C "$upload" 2>/dev/null)" != "$label" ]; then
      chcon --reference="$pin" "$upload" 2>/dev/null
      [ "$(stat -c %C "$upload" 2>/dev/null)" = "$label" ] || inplace=yes
    fi
  fi

  if [ "$inplace" = no ]; then
    if mv -fT "$upload" "$target" 2>/dev/null; then
      echo replaced
      leave 0
    fi
    [ -f "$upload" ] || {
      echo "The uploaded copy disappeared while replacing the file" >&2
      leave 16
    }
  fi

  # Запись в тот же файл сохраняет владельца, права, ссылки, ACL и метку.
  # Она не атомарна, поэтому прежнее содержимое сначала копируется и сверяется.
  [ -w "$pin" ] || {
    echo "This file cannot be written by the connected user" >&2
    leave 16
  }
  if [ "$special" = yes ] && [ "$me" != 0 ] && [ "$me" != "$owner" ]; then
    echo "Saving this file would remove its setuid or setgid bit, and only its owner can put it back" >&2
    leave 16
  fi
  if [ "$pinned" = no ]; then
    # Без /proc запись идёт по пути. Это безопасно, только если подменить
    # файл в каталоге может лишь сам пользователь или root.
    parent=${target%/*}
    [ -n "$parent" ] || parent=/
    parent_props=$(stat -c '%u:%A' "$parent" 2>/dev/null) || leave 16
    case "${parent_props%%:*}" in
      "$me" | 0) ;;
      *)
        echo "This file can only be rewritten in place, and without /proc that is not safe in a directory owned by another user" >&2
        leave 16
        ;;
    esac
    case "${parent_props#*:}" in
      ?????w???? | ????????w?)
        echo "This file can only be rewritten in place, and without /proc that is not safe in a directory other users can write to" >&2
        leave 16
        ;;
    esac
  fi

  chmod 600 "$upload" 2>/dev/null
  [ -n "$target_sum" ] || target_sum=$(sum_of "$pin") || leave 16
  [ -n "$temp_sum" ] || temp_sum=$(sum_of "$upload") || leave 12

  (umask 077 && cp "$pin" "$backup") 2>/dev/null &&
    [ "$(sum_of "$backup")" = "$target_sum" ] || {
    rm -f "$backup"
    echo "Could not save a backup copy next to the upload" >&2
    leave 13
  }

  # Возвращает прежнее содержимое и права из копии и завершает скрипт.
  put_back() {
    trap '' HUP INT TERM
    cat "$backup" >"$pin" 2>/dev/null
    chmod "$rights" "$pin" 2>/dev/null
    echo "$backup_path"
    if [ "$(sum_of "$pin")" = "$target_sum" ]; then
      leave_with_backup 14
    fi
    leave_with_backup 15
  }

  trap put_back HUP INT TERM
  cat "$upload" >"$pin" 2>/dev/null
  if [ "$(sum_of "$pin")" = "$temp_sum" ]; then
    if [ "$(stat -Lc '%u:%g:%a' "$pin" 2>/dev/null)" != "$props" ]; then
      chmod "$rights" "$pin" 2>/dev/null
      if [ "$(stat -Lc '%u:%g:%a' "$pin" 2>/dev/null)" != "$props" ]; then
        echo "The file's permissions could not be kept" >&2
        put_back
      fi
    fi
    trap - HUP INT TERM
    rm -f "$backup"
    echo inplace
    leave 0
  fi

  if [ "$(sum_of "$pin")" = "$target_sum" ]; then
    trap - HUP INT TERM
    rm -f "$backup"
    echo "The file could not be written" >&2
    leave 16
  fi

  put_back
}

main "$@"
