# Изменение файрвола с автоматическим откатом: включение и правило, которое
# может сузить доступ. Выполняется от root.
#
# Перед изменением запускается фоновый процесс отката: если приложение за
# отведённый срок не подтвердит, что новое SSH-соединение проходит, он сам
# вернёт прежнее состояние. Так доступ возвращается, даже если соединение, по
# которому пришла команда, не пережило изменение.
#
#   sh -s -- enable PROVIDER PORT ADD SECONDS
#   sh -s -- rule ufw SECONDS COUNT WORD... [COUNT WORD...]
#   sh -s -- rule firewalld SECONDS ZONE add|remove port|service|rich-rule VALUE
#   sh -s -- confirm DIR
#   sh -s -- rollback DIR PROVIDER [rule]
#
#   PROVIDER  ufw или firewalld
#   PORT      порт SSH, который должен остаться открытым
#   ADD       yes, если разрешающее правило для порта надо добавить
#   SECONDS   срок, после которого изменение откатывается
#   COUNT WORD...  команда ufw: число её слов и сами слова, например
#             `3 prepend deny 8080/tcp`. Команд может быть несколько, они
#             выполняются по порядку под одним откатом: запрет поверх такого
#             же разрешения ставится удалением разрешения и вставкой запрета,
#             потому что `ufw prepend` существующее правило не заменяет
#   ZONE      зона firewalld, в работающих настройках которой меняется правило
#   DIR       каталог отката из ответа режима enable или rule
#   rule      откатывается правило, а не включение: файрвол не выключается
#
# Правило UFW откатывается возвратом файлов правил и `ufw reload`: так
# возвращается и порядок правил. Правило firewalld меняется только в
# работающих настройках и откатывается обратной командой; в постоянные его
# записывает приложение после подтверждения.
#
# stdout: одна строка
#   armed DIR     изменение сделано, откат взведён
#   already       файрвол уже был включён, ничего не сделано
#   confirmed     откат отменён, изменение остаётся
#   expired       откат уже сработал или каталог не тот
#   rolled-back   прежнее состояние возвращено
#
# Код выхода:
#   0   действие выполнено
#   10  подтверждение опоздало (expired)
#   12  ничего не изменено: неверные аргументы или не удалось взвести откат
#   13  ничего не изменено: файлов правил UFW нет на привычном месте, и
#       вернуть их было бы нечем
#   16  изменить не удалось, прежнее состояние возвращено; причина в stderr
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

# Возвращает правила к тем, что были до изменения. Один текст для отката по
# сроку и по команде: запускается отдельной оболочкой, каталог отката —
# первый аргумент. Что возвращать, записано в каталоге при взведении.
undo_rule='
  case "$(cat "$1/kind" 2>/dev/null)" in
    ufw)
      cp -p "$1/user.rules" /etc/ufw/user.rules || exit 1
      [ ! -f "$1/user6.rules" ] || cp -p "$1/user6.rules" /etc/ufw/user6.rules || exit 1
      ufw reload
      ;;
    firewalld) firewall-cmd --zone="$(cat "$1/zone")" "$(cat "$1/undo")" ;;
    *) exit 1 ;;
  esac'

# Запускает процесс отката правила, отвязанный от сеанса, как start_timer.
# Пока в каталоге лежит отметка busy, команда ещё меняет правила: вернуть их
# раньше неё значило бы оставить последнее слово за ней. Откат ждёт её конца,
# но не дольше двух минут.
start_rule_timer() {
  detach=
  command -v setsid >/dev/null 2>&1 && detach=setsid
  $detach sh -c '
    trap "" HUP
    sleep "$1"
    mv "$2/armed" "$2/firing" 2>/dev/null || exit 0
    waited=0
    while [ -e "$2/busy" ] && [ "$waited" -lt 120 ]; do
      sleep 1
      waited=$((waited + 1))
    done
    sh -c "$3" servmgrbox-firewall-undo "$2"
    rm -rf "$2"
  ' servmgrbox-firewall-rollback "$seconds" "$dir" "$undo_rule" </dev/null >/dev/null 2>&1 &
}

# Проверяет запись команд ufw: перед каждой стоит число её слов.
valid_commands() {
  [ $# -gt 0 ] || return 1
  while [ $# -gt 0 ]; do
    count=$1
    shift
    case "$count" in ''|0|*[!0-9]*) return 1 ;; esac
    [ "$count" -le $# ] || return 1
    shift "$count"
  done
}

# Выполняет команды ufw по порядку; останавливается на первой неудаче.
run_commands() {
  while [ $# -gt 0 ]; do
    count=$1
    shift
    (
      # Оставляет в списке первые count слов: дописывает их в конец и
      # убирает всё, что было до них.
      total=$#
      index=0
      for word do
        [ "$index" -ge "$count" ] || set -- "$@" "$word"
        index=$((index + 1))
      done
      shift "$total"
      ufw "$@"
    ) || return 1
    shift "$count"
  done
}

# Создаёт каталог отката с отметкой; при неудаче ничего не меняет и выходит
# с кодом 12.
arm() {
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
}

# Отменяет изменение правила после сбоя команды: останавливает откат,
# печатает причину и выходит с кодом 16. UFW мог успеть изменить часть
# правил, поэтому его файлы возвращаются. Команда firewalld одна и либо
# выполнилась, либо нет; обратная команда после её сбоя убрала бы правило,
# которое было и раньше.
fail_rule() {
  echo "$1" >&2
  [ -s "$dir/error" ] && cat "$dir/error" >&2
  if mv "$dir/armed" "$dir/firing" 2>/dev/null; then
    [ "$provider" != ufw ] || sh -c "$undo_rule" servmgrbox-firewall-undo "$dir" >/dev/null 2>&1
    rm -rf "$dir"
  else
    # Срок уже вышел: прежние правила вернёт процесс отката, он ждёт только
    # снятия отметки.
    rm -f "$dir/busy"
  fi
  exit 16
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
    arm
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
  rule)
    provider=$2
    seconds=$3
    valid_provider || exit 12
    case "$seconds" in ''|*[!0-9]*) exit 12 ;; esac
    shift 3
    case "$provider" in
      ufw)
        valid_commands "$@" || exit 12
        # Без этих файлов вернуть прежние правила было бы нечем.
        [ -f /etc/ufw/user.rules ] || {
          echo "The rule files of UFW were not found in /etc/ufw" >&2
          exit 13
        }
        arm
        cp -p /etc/ufw/user.rules "$dir/user.rules" || { rm -rf "$dir"; exit 12; }
        [ ! -f /etc/ufw/user6.rules ] || cp -p /etc/ufw/user6.rules "$dir/user6.rules" || {
          rm -rf "$dir"
          exit 12
        }
        echo ufw >"$dir/kind"
        : >"$dir/busy"
        start_rule_timer
        run_commands "$@" >/dev/null 2>"$dir/error" || fail_rule "UFW refused the rule"
        ;;
      firewalld)
        zone=$1
        verb=$2
        kind=$3
        value=$4
        [ $# -eq 4 ] || exit 12
        case "$zone" in ''|*[!A-Za-z0-9_-]*) exit 12 ;; esac
        case "$verb" in add) back=remove ;; remove) back=add ;; *) exit 12 ;; esac
        case "$kind" in port|service|rich-rule) ;; *) exit 12 ;; esac
        [ -n "$value" ] || exit 12
        arm
        echo firewalld >"$dir/kind"
        printf '%s\n' "$zone" >"$dir/zone"
        printf '%s\n' "--$back-$kind=$value" >"$dir/undo"
        : >"$dir/busy"
        start_rule_timer
        firewall-cmd --zone="$zone" "--$verb-$kind=$value" >/dev/null 2>"$dir/error" ||
          fail_rule "firewalld refused the rule"
        ;;
    esac
    rm -f "$dir/busy"
    # Команда шла дольше срока: процесс отката уже забрал отметку и ждал
    # только её конца. Ответ даётся, когда прежние правила возвращены.
    if [ ! -f "$dir/armed" ]; then
      waited=0
      while [ -d "$dir" ] && [ "$waited" -lt 30 ]; do
        sleep 1
        waited=$((waited + 1))
      done
      echo "Changing the rule took longer than the rollback deadline, so it was undone" >&2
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
    if [ "$4" = rule ]; then
      # Если отметку уже забрал процесс отката, прежние правила вернёт он.
      # Файрвол здесь не выключается ни в каком случае.
      if valid_dir "$dir" && mv "$dir/armed" "$dir/firing" 2>/dev/null; then
        sh -c "$undo_rule" servmgrbox-firewall-undo "$dir" >/dev/null 2>"$dir/error" || {
          echo "The previous rules could not be put back" >&2
          cat "$dir/error" >&2
          exit 16
        }
        rm -rf "$dir"
      fi
      echo rolled-back
      exit 0
    fi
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
