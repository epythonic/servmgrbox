# Состояние файрвола сервера: UFW и firewalld. Выполняется от root: без него
# обе программы не отвечают. Ничего не меняет.
#
#   MARK [SERVER_ADDRESS]
#
#   SERVER_ADDRESS  адрес, на который сервер принял SSH-соединение: по нему
#                   находится интерфейс и зона firewalld
#
# Ответ делится на части строками «MARK, пробел, имя части» (script_output.rs).
# Части есть только у установленной программы.
#
#   rollback             «pending yes», пока прежнее изменение ещё может быть
#                        отменено процессом отката (firewall_change.sh)
#   ufw                  «version N», «active yes|no», «incoming deny|allow|reject|unknown»
#   ufw-rules            правила, как их печатает `ufw show added`, без заголовка
#   ufw-failed           что ответила программа, если включена ли она, узнать не вышло
#   ufw-apps             файлы профилей приложений: по ним узнаются порты профиля
#   firewalld            «running yes|no», «zone ИМЯ», «zones ИМЯ ИМЯ»
#   firewalld-runtime    `--list-all` зоны из работающих настроек; нет у остановленного
#   firewalld-permanent  то же из постоянных настроек
#   firewalld-services   «service ИМЯ», затем строки портов из описания службы
#                        или слово missing, если описания нет
#   firewalld-failed     что ответила программа, если настройки не прочитались
#
# Правила UFW читаются из `ufw show added`: `ufw status` у выключенного
# файрвола правил не печатает. Код выхода 0: другой означает, что не дали
# права root. Рассчитан на POSIX sh.
mark=$1
address=$2
LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
export LC_ALL PATH
part() { printf '%s %s\n' "$mark" "$1"; }

# Каталоги отката создаёт root; чужой с таким же именем ничего не значит.
# Каталог, процесс которого уже не работает, никого не ждёт.
for dir in /run/servmgrbox-firewall-?????? /tmp/servmgrbox-firewall-??????; do
  [ -d "$dir" ] && [ ! -L "$dir" ] && [ -O "$dir" ] || continue
  [ -e "$dir/armed" ] || [ -e "$dir/firing" ] || continue
  timer=$(cat "$dir/timer" 2>/dev/null)
  [ -z "$timer" ] || kill -0 "$timer" 2>/dev/null || continue
  part rollback
  echo "pending yes"
  break
done

if command -v ufw >/dev/null 2>&1; then
  part ufw
  echo "version $(ufw version 2>/dev/null | awk 'NR == 1 { print $2 }')"
  # Сбой программы — не «выключен»: на выключенном файрволе изменения идут
  # без отката.
  status=$(ufw status 2>&1)
  code=$?
  failed=
  case "$code $(printf '%s\n' "$status" | head -n 1)" in
    "0 Status: active") echo "active yes" ;;
    "0 Status: inactive") echo "active no" ;;
    *) failed="ufw status answered with code $code. $status" ;;
  esac
  # Политику печатает только включённый файрвол, а хранит её этот файл.
  policy=$(sed -n 's/^DEFAULT_INPUT_POLICY="\{0,1\}\([A-Za-z]*\).*/\1/p' /etc/default/ufw 2>/dev/null | tail -n 1)
  case "$policy" in
    DROP) echo "incoming deny" ;;
    REJECT) echo "incoming reject" ;;
    ACCEPT) echo "incoming allow" ;;
    *) echo "incoming unknown" ;;
  esac
  part ufw-rules
  ufw show added 2>&1 | sed 1d
  if [ -n "$failed" ]; then
    part ufw-failed
    printf '%s\n' "$failed"
  fi
  part ufw-apps
  cat /etc/ufw/applications.d/* 2>/dev/null
fi

if command -v firewall-cmd >/dev/null 2>&1; then
  part firewalld
  runtime=
  failed=
  # 252 — firewalld не запущен. Любой другой сбой значит «неизвестно».
  zones=$(firewall-cmd --get-active-zones 2>/dev/null)
  code=$?
  if [ "$code" -ne 0 ] && [ "$code" -ne 252 ]; then
    failed="firewall-cmd answered with code $code. $(firewall-cmd --get-active-zones 2>&1)"
  elif [ "$code" -eq 0 ]; then
    echo "running yes"
    interface=
    if [ -n "$address" ] && command -v ip >/dev/null 2>&1; then
      interface=$(ip -o addr show 2>/dev/null | address=$address awk '
        { split($4, parts, "/"); if (parts[1] == ENVIRON["address"]) { print $2; exit } }')
    fi
    # Зона интерфейса; если он ни к одной не приписан, действует зона по
    # умолчанию. Предупреждения firewall-cmd в ответ не попадают: в них бывают
    # целые фразы, и первая строка перестала бы быть именем зоны.
    zone=$(printf '%s\n' "$zones" | interface=$interface awk '
      !/^ / { name = $1 }
      /^ +interfaces:/ { for (i = 2; i <= NF; i++) if ($i == ENVIRON["interface"]) { print name; exit } }')
    [ -n "$zone" ] || zone=$(firewall-cmd --get-default-zone 2>/dev/null)
    echo "zone $zone"
    echo "zones $(printf '%s\n' "$zones" | awk '!/^ / && NF { printf "%s ", $1 }')"
    runtime=$(firewall-cmd --zone="$zone" --list-all 2>/dev/null) ||
      failed="The settings of firewalld could not be read. $(firewall-cmd --zone="$zone" --list-all 2>&1)"
    permanent=$(firewall-cmd --permanent --zone="$zone" --list-all 2>/dev/null) ||
      failed="The settings of firewalld could not be read. $(firewall-cmd --permanent --zone="$zone" --list-all 2>&1)"
  else
    echo "running no"
    zone=$(firewall-offline-cmd --get-default-zone 2>/dev/null)
    echo "zone $zone"
    echo "zones"
    permanent=$(firewall-offline-cmd --zone="$zone" --list-all 2>/dev/null) ||
      failed="The settings of firewalld could not be read. $(firewall-offline-cmd --zone="$zone" --list-all 2>&1)"
  fi
  if [ -n "$failed" ]; then
    part firewalld-failed
    printf '%s\n' "$failed"
  else
    if [ -n "$runtime" ]; then
      part firewalld-runtime
      printf '%s\n' "$runtime"
    fi
    part firewalld-permanent
    printf '%s\n' "$permanent"
    part firewalld-services
    for name in $(printf '%s\n%s\n' "$runtime" "$permanent" | sed -n 's/^ *services: *//p' | tr ' ' '\n' | sort -u); do
      case "$name" in *[!A-Za-z0-9_.-]*) continue ;; esac
      echo "service $name"
      # Своё описание службы в /etc перекрывает то, что пришло с пакетом.
      found=no
      for file in "/etc/firewalld/services/$name.xml" "/usr/lib/firewalld/services/$name.xml"; do
        if [ -f "$file" ]; then
          found=yes
          grep -E '<(port|include) ' "$file"
          break
        fi
      done
      [ "$found" = yes ] || echo missing
    done
  fi
fi
exit 0
