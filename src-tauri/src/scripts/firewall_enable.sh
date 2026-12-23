# Включение файрвола с автоматическим откатом. Выполняется от root.
#
# Перед включением запускается фоновый процесс отката: если приложение за
# отведённый срок не подтвердит, что новое SSH-соединение проходит, он сам
# выключит файрвол. Так доступ возвращается, даже если соединение, по
# которому пришла команда, не пережило включение.
#
#   sh -s -- enable PROVIDER PORT ADD SECONDS
#   sh -s -- confirm DIR
#   sh -s -- rollback DIR PROVIDER
#
#   PROVIDER  ufw или firewalld
#   PORT      порт SSH, который должен остаться открытым
#   ADD       yes, если разрешающее правило для порта надо добавить
#   SECONDS   срок, после которого включение откатывается
#   DIR       каталог отката из ответа режима enable
#
# stdout: одна строка
#   armed DIR     файрвол включён, откат взведён
#   already       файрвол уже был включён, ничего не сделано
#   confirmed     откат отменён, файрвол остаётся включённым
#   expired       откат уже сработал или каталог не тот
#   rolled-back   файрвол выключен
#
# Код выхода:
#   0   действие выполнено
#   10  подтверждение опоздало (expired)
#   12  ничего не изменено: неверные аргументы или не удалось взвести откат
#   16  включить не удалось, файрвол выключен; причина в stderr
#
# Отметка в каталоге решает спор между подтверждением и откатом: оба
# переименовывают файл armed, и действует тот, у кого это получилось.

LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH

mode=$1

# Включён ли файрвол сейчас.
is_active() {
  case "$provider" in
    ufw) ufw status 2>/dev/null | head -n 1 | grep -qi '^Status: active' ;;
    firewalld) [ "$(firewall-cmd --state 2>/dev/null)" = running ] ;;
  esac
}

# Включает файрвол сейчас и при загрузке.
turn_on() {
  case "$provider" in
    ufw) ufw --force enable ;;
    firewalld) systemctl enable --now firewalld ;;
  esac
}

# Выключает файрвол сейчас и при загрузке.
turn_off() {
  case "$provider" in
    ufw) ufw disable ;;
    firewalld) systemctl disable --now firewalld ;;
  esac
}

# Разрешает входящие соединения на порт SSH. firewalld ещё не запущен,
# поэтому правило пишется в его постоянную конфигурацию.
allow_ssh() {
  case "$provider" in
    ufw) ufw allow "$port/tcp" ;;
    firewalld) firewall-offline-cmd --add-port="$port/tcp" ;;
  esac
}

# Проверяет, что путь похож на каталог отката и это настоящий каталог:
# от root по этому пути выполняется rm -rf.
valid_dir() {
  case "$1" in
    /run/servmgrbox-firewall-??????|/tmp/servmgrbox-firewall-??????) ;;
    *) return 1 ;;
  esac
  [ -d "$1" ] && [ ! -L "$1" ]
}

# Проверяет имя файрвола.
valid_provider() {
  case "$provider" in
    ufw|firewalld) ;;
    *) return 1 ;;
  esac
}

# Запускает процесс отката, отвязанный от сеанса. SIGHUP игнорируется:
# sudo с псевдотерминалом посылает его при завершении команды.
start_timer() {
  detach=
  command -v setsid >/dev/null 2>&1 && detach=setsid
  $detach sh -c '
    trap "" HUP
    sleep "$1"
    mv "$2/armed" "$2/firing" 2>/dev/null || exit 0
    case "$3" in
      ufw) ufw disable ;;
      firewalld) systemctl disable --now firewalld ;;
    esac
    rm -rf "$2"
  ' servmgrbox-firewall-rollback "$seconds" "$dir" "$provider" </dev/null >/dev/null 2>&1 &
}

# Отменяет включение после сбоя: останавливает откат, выключает файрвол,
# печатает причину и выходит с кодом 16.
fail() {
  mv "$dir/armed" "$dir/firing" 2>/dev/null
  turn_off >/dev/null 2>&1
  echo "$1" >&2
  [ -s "$dir/error" ] && cat "$dir/error" >&2
  rm -rf "$dir"
  exit 16
}

case "$mode" in
  enable)
    provider=$2
    port=$3
    add=$4
    seconds=$5
    valid_provider || exit 12
    case "$port" in ''|*[!0-9]*) exit 12 ;; esac
    case "$seconds" in ''|*[!0-9]*) exit 12 ;; esac
    case "$add" in yes|no) ;; *) exit 12 ;; esac
    if is_active; then
      echo already
      exit 0
    fi
    dir=$(mktemp -d /run/servmgrbox-firewall-XXXXXX 2>/dev/null) ||
      dir=$(mktemp -d /tmp/servmgrbox-firewall-XXXXXX 2>/dev/null) || {
      echo "The rollback could not be prepared" >&2
      exit 12
    }
    : >"$dir/armed" || {
      rmdir "$dir"
      echo "The rollback could not be prepared" >&2
      exit 12
    }
    start_timer
    if [ "$add" = yes ]; then
      allow_ssh >/dev/null 2>"$dir/error" || fail "The rule for the SSH port could not be added"
    fi
    turn_on >/dev/null 2>"$dir/error" || fail "The firewall could not be enabled"
    is_active || fail "The firewall did not become active"
    # Включение могло идти дольше срока. Тогда процесс отката уже забрал
    # отметку и «выключил» файрвол, который ещё не был включён, а включился
    # он после этого. Оставлять его включённым без отката нельзя.
    if [ ! -f "$dir/armed" ]; then
      turn_off >/dev/null 2>&1
      rm -rf "$dir"
      echo "Enabling the firewall took longer than the rollback deadline, so it was turned off again" >&2
      exit 16
    fi
    echo "armed $dir"
    exit 0
    ;;
  confirm)
    dir=$2
    if valid_dir "$dir" && mv "$dir/armed" "$dir/confirmed" 2>/dev/null; then
      rm -rf "$dir"
      echo confirmed
      exit 0
    fi
    echo expired
    exit 10
    ;;
  rollback)
    dir=$2
    provider=$3
    valid_provider || exit 12
    # Если отметку уже забрал процесс отката, он выключает файрвол сам;
    # повторное выключение безвредно.
    valid_dir "$dir" && mv "$dir/armed" "$dir/firing" 2>/dev/null
    if is_active; then
      turn_off >/dev/null 2>&1
      if is_active; then
        echo "The firewall could not be disabled" >&2
        exit 16
      fi
    fi
    valid_dir "$dir" && rm -rf "$dir"
    echo rolled-back
    exit 0
    ;;
  *)
    exit 12
    ;;
esac
