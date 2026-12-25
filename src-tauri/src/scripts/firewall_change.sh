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
#   sh -s -- confirm DIR [CLIENT_PORT SERVER_PORT]
#   sh -s -- rollback DIR
#
#   PROVIDER  ufw или firewalld
#   PORT      порт SSH, который должен остаться открытым
#   ADD       yes, если разрешающее правило для порта надо добавить
#   SECONDS   срок, после которого изменение откатывается. 0 у rule ufw —
#             срока нет: изменение доступ не сужает, а нужно только, чтобы
#             несколько команд выполнились все или ни одной
#   COUNT WORD...  команда ufw: число её слов и сами слова, например
#             `3 prepend deny 8080/tcp`. Команд может быть несколько, они
#             выполняются по порядку под одним откатом: запрет поверх такого
#             же разрешения ставится удалением разрешения и вставкой запрета,
#             потому что `ufw prepend` существующее правило не заменяет
#   ZONE      зона firewalld, в работающих настройках которой меняется правило
#   DIR       каталог отката из ответа режима enable или rule
#   CLIENT_PORT, SERVER_PORT  порты соединения, по которому пришло
#             подтверждение, из SSH_CONNECTION
#
# Правило UFW откатывается возвратом файлов правил и `ufw reload`: так
# возвращается и порядок правил. Правило firewalld меняется только в
# работающих настройках и откатывается обратной командой; в постоянные его
# записывает приложение после подтверждения.
#
# stdout: одна строка
#   armed DIR     изменение сделано, откат взведён
#   done          изменение сделано, срока у него нет
#   already       файрвол уже был включён, ничего не сделано
#   confirmed     откат отменён, изменение остаётся
#   known         соединение с такими портами ядро помнило и до изменения: оно
#                 прошло бы и сквозь закрытый порт, поэтому ничего не
#                 подтверждает. Откат остаётся взведённым
#   expired       каталога отката уже нет или он не тот
#   gone          то же в ответ на rollback
#   rolled-back   прежнее состояние возвращено
#
# Каталога нет и после отката, и после подтверждения, ответ на которое не
# дошёл. Что из двух случилось, expired и gone не говорят: это видно только по
# состоянию файрвола, и читает его приложение.
#
# Код выхода:
#   0   действие выполнено
#   10  каталога отката уже нет (expired)
#   11  то же в ответ на rollback (gone)
#   12  ничего не изменено: неверные аргументы или не удалось взвести откат
#   13  ничего не изменено: файлов правил UFW нет на привычном месте, и
#       вернуть их было бы нечем
#   14  подтверждение не принято (known)
#   16  изменить не удалось, прежнее состояние возвращено; причина в stderr
#   17  прежнее состояние вернуть пока не удалось; откат остаётся взведённым
#       и пробует снова сам
#
# Отметка в каталоге решает спор между подтверждением и откатом: оба
# переименовывают файл armed, и действует тот, у кого это получилось. Пока в
# каталоге лежит armed или firing, а процесс из файла timer жив, прежнее
# изменение ещё может быть отменено: новое поверх него начинать нельзя
# (firewall_state.sh сообщает об этом).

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

# Возвращает то, что было до изменения; успех — только когда вернулось. Один
# текст для отката по сроку и по команде: запускается отдельной оболочкой,
# каталог отката — первый аргумент. Что возвращать, записано в каталоге при
# взведении.
undo='
  case "$(cat "$1/kind" 2>/dev/null)" in
    enable-ufw)
      ufw disable
      ufw status | head -n 1 | grep -qi "^Status: inactive"
      ;;
    enable-firewalld)
      systemctl disable --now firewalld
      [ "$(firewall-cmd --state 2>/dev/null)" != running ]
      ;;
    ufw)
      cp -p "$1/user.rules" /etc/ufw/user.rules || exit 1
      [ ! -f "$1/user6.rules" ] || cp -p "$1/user6.rules" /etc/ufw/user6.rules || exit 1
      ufw reload
      ;;
    firewalld) firewall-cmd --zone="$(cat "$1/zone")" "$(cat "$1/undo")" ;;
    nothing) ;;
    *) exit 1 ;;
  esac'

# Запускает процесс отката, отвязанный от сеанса. SIGHUP игнорируется: sudo с
# псевдотерминалом посылает его при завершении команды. Пока в каталоге лежит
# отметка busy, команда ещё меняет файрвол: вернуть его раньше неё значило бы
# оставить последнее слово за ней. Откат ждёт её конца, но не дольше двух
# минут, а неудачный пробует снова.
start_timer() {
  detach=
  command -v setsid >/dev/null 2>&1 && detach=setsid
  $detach sh -c '
    trap "" HUP
    echo "$$" >"$2/timer"
    sleep "$1"
    mv "$2/armed" "$2/firing" 2>/dev/null || exit 0
    waited=0
    while [ -e "$2/busy" ] && [ "$waited" -lt 120 ]; do
      sleep 1
      waited=$((waited + 1))
    done
    tries=1
    until sh -c "$3" servmgrbox-firewall-undo "$2"; do
      if [ "$tries" -ge 20 ]; then
        mv "$2/firing" "$2/failed"
        exit 1
      fi
      tries=$((tries + 1))
      sleep 3
    done
    rm -rf "$2"
  ' servmgrbox-firewall-rollback "$1" "$dir" "$undo" </dev/null >/dev/null 2>&1 &
}

# Возвращает прежнее состояние сейчас; отметку armed вызывающий уже забрал.
# При неудаче взводит откат снова: процесс, который его ждёт, ещё спит или
# запускается новый.
undo_now() {
  if sh -c "$undo" servmgrbox-firewall-undo "$dir" >/dev/null 2>"$dir/undo-error"; then
    rm -rf "$dir"
    return 0
  fi
  echo "The previous state could not be put back yet" >&2
  cat "$dir/undo-error" >&2
  mv "$dir/firing" "$dir/armed"
  timer=$(cat "$dir/timer" 2>/dev/null)
  { [ -n "$timer" ] && kill -0 "$timer" 2>/dev/null; } || start_timer 1
  return 1
}

# Ждёт, пока процесс отката закончит работу и уберёт каталог.
wait_gone() {
  waited=0
  while [ -d "$dir" ] && [ "$waited" -lt 30 ]; do
    sleep 1
    waited=$((waited + 1))
  done
  [ ! -d "$dir" ]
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

# Записывает порты соединений, о которых ядро помнит до изменения. Файрвол
# пропускает их мимо своих правил, а помнит ядро и давно закрытые: конца
# соединения оно не видит, пока файрвол выключен. Адреса не сравниваются: ядро и
# SSH пишут IPv6 по-разному. Таблицу показывает не каждое ядро (в Ubuntu и
# Alpine её нет); тогда список пуст, и подтверждение принимается любое.
remember() {
  { cat /proc/net/nf_conntrack 2>/dev/null || conntrack -L -p tcp 2>/dev/null; } | awk '
    / ?tcp / {
      from = ""
      to = ""
      for (i = 1; i <= NF; i++) {
        if (from == "" && $i ~ /^sport=/) from = substr($i, 7)
        if (to == "" && $i ~ /^dport=/) to = substr($i, 7)
      }
      print from, to
      print to, from
    }' >"$dir/known" 2>/dev/null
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
  remember
}

# Отменяет изменение после сбоя: печатает причину, возвращает прежнее
# состояние и выходит с кодом 16, а если вернуть не вышло — 17. Команда
# firewalld над правилом одна и либо выполнилась, либо нет; обратная команда
# после её сбоя убрала бы правило, которое было и раньше.
fail() {
  echo "$1" >&2
  [ -s "$dir/error" ] && cat "$dir/error" >&2
  [ "$(cat "$dir/kind")" != firewalld ] || echo nothing >"$dir/kind"
  rm -f "$dir/busy"
  if mv "$dir/armed" "$dir/firing" 2>/dev/null; then
    undo_now || exit 17
  else
    # Срок уже вышел: прежнее состояние возвращает процесс отката.
    wait_gone || exit 17
  fi
  exit 16
}

# Сообщает, что изменение сделано и откат взведён. Если команда шла дольше
# срока, процесс отката уже забрал отметку и ждал только её конца: ответ
# даётся, когда прежнее состояние возвращено.
report_armed() {
  rm -f "$dir/busy"
  if [ ! -f "$dir/armed" ]; then
    wait_gone || exit 17
    echo "$1 took longer than the rollback deadline, so it was undone" >&2
    exit 16
  fi
  echo "armed $dir"
  exit 0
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
    echo "enable-$provider" >"$dir/kind"
    : >"$dir/busy"
    start_timer "$seconds"
    if [ "$add" = yes ]; then
      allow_ssh >/dev/null 2>"$dir/error" || fail "The rule for the SSH port could not be added"
    fi
    turn_on >/dev/null 2>"$dir/error" || fail "The firewall could not be enabled"
    is_active || fail "The firewall did not become active"
    report_armed "Enabling the firewall"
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
        [ "$seconds" -eq 0 ] || start_timer "$seconds"
        run_commands "$@" >/dev/null 2>"$dir/error" || fail "UFW refused the rule"
        if [ "$seconds" -eq 0 ]; then
          rm -rf "$dir"
          echo done
          exit 0
        fi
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
        [ -n "$value" ] && [ "$seconds" -gt 0 ] || exit 12
        arm
        echo firewalld >"$dir/kind"
        printf '%s\n' "$zone" >"$dir/zone"
        printf '%s\n' "--$back-$kind=$value" >"$dir/undo"
        : >"$dir/busy"
        start_timer "$seconds"
        firewall-cmd --zone="$zone" "--$verb-$kind=$value" >/dev/null 2>"$dir/error" ||
          fail "firewalld refused the rule"
        ;;
    esac
    report_armed "Changing the rule"
    ;;
  confirm)
    dir=$2
    if [ -n "$4" ] && valid_dir "$dir" && grep -Fqx "$3 $4" "$dir/known" 2>/dev/null; then
      echo known
      exit 14
    fi
    if valid_dir "$dir" && mv "$dir/armed" "$dir/confirmed" 2>/dev/null; then
      rm -rf "$dir"
      echo confirmed
      exit 0
    fi
    # Отметку забрал процесс отката: пока он работает, исхода ещё нет.
    if valid_dir "$dir"; then wait_gone || exit 17; fi
    echo expired
    exit 10
    ;;
  rollback)
    dir=$2
    valid_dir "$dir" || {
      echo gone
      exit 11
    }
    if mv "$dir/armed" "$dir/firing" 2>/dev/null; then
      undo_now || exit 17
    else
      wait_gone || exit 17
      echo gone
      exit 11
    fi
    echo rolled-back
    exit 0
    ;;
  *)
    exit 12
    ;;
esac
