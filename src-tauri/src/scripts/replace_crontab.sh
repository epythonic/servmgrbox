# Устанавливает новый crontab подключённого пользователя, но только если
# нынешний всё ещё тот, который приложение прочитало мгновение назад.
#
#   sh -s -- TEMP EXPECT VERIFY
#
#   TEMP    новый crontab, уже загруженный, доступный только владельцу
#   EXPECT  sha256 того, что `crontab -l` должен вывести сейчас, или "absent",
#           если у пользователя не должно быть crontab
#   VERIFY  "sha256:<hex>": каким должен быть TEMP
#
# Код возврата. При успехе в stdout ещё печатается "written"; код 0 без этого
# слова значит, что скрипт не выполнялся.
#   0   установлен
#   10  crontab не тот, что указан в EXPECT; ничего не изменено
#   11  нет нужной программы; ничего не изменено
#   12  TEMP загружен не полностью; ничего не изменено
#   14  установка не удалась, прежний crontab возвращён
#   15  установка не удалась, прежний crontab вернуть не удалось;
#       в stdout путь к его копии
#   16  crontab не удалось прочитать или он не принят; ничего не изменено
#
# Тело скрипта — одна функция, вызванная в последней строке: обрезанный при
# передаче скрипт даёт синтаксическую ошибку и ничего не делает.

main() {
  temp=$1
  expect=$2
  verify=$3
  snap="$temp.cur"
  now="$temp.now"
  err="$temp.err"

  for tool in crontab sha256sum cat rm; do
    command -v "$tool" >/dev/null 2>&1 || {
      echo "The server has no $tool command" >&2
      rm -f "$temp" 2>/dev/null
      exit 11
    }
  done

  # sha256 файла в шестнадцатеричном виде; ошибка, если файл не прочитать.
  sum_of() {
    sum_line=$(sha256sum <"$1") || return 1
    printf '%s' "${sum_line%% *}"
  }

  # Убирает загрузку и рабочие файлы и завершает скрипт.
  stop() {
    rm -f "$temp" "$snap" "$now" "$err"
    exit "$1"
  }

  # Ответы, означающие «у пользователя нет crontab»: Vixie cron и cronie,
  # затем BusyBox.
  no_crontab() {
    case "$1" in
      *"
"*) return 1 ;;
      "no crontab for "* | "crontab: no crontab for "*) return 0 ;;
      "crontab: can't open '"*"': No such file or directory") return 0 ;;
    esac
    return 1
  }

  [ -f "$temp" ] && [ ! -L "$temp" ] || {
    echo "The uploaded crontab is missing" >&2
    exit 12
  }
  [ "sha256:$(sum_of "$temp")" = "$verify" ] || {
    echo "The uploaded crontab is incomplete" >&2
    stop 12
  }

  (umask 077 && : >"$snap" && : >"$now" && : >"$err") || stop 16

  if crontab -l >"$snap" 2>"$err"; then
    had=yes
    [ "$expect" != absent ] && [ "$(sum_of "$snap")" = "$expect" ] || stop 10
  else
    had=no
    if ! no_crontab "$(cat "$err")" || [ -s "$snap" ]; then
      cat "$err" >&2
      stop 16
    fi
    [ "$expect" = absent ] || stop 10
  fi

  if crontab "$temp" 2>"$err"; then
    echo written
    stop 0
  fi
  cat "$err" >&2

  # Установка не удалась. Выясняем, остался ли прежний crontab нетронутым.
  if crontab -l >"$now" 2>/dev/null; then
    [ "$had" = yes ] && [ "$(sum_of "$now")" = "$(sum_of "$snap")" ] && stop 16
  else
    [ "$had" = no ] && stop 16
  fi

  if [ "$had" = yes ]; then
    if crontab "$snap" 2>/dev/null; then
      stop 14
    fi
    echo "$snap"
    rm -f "$temp" "$now" "$err"
    exit 15
  fi
  crontab -r 2>/dev/null
  stop 14
}

main "$@"
