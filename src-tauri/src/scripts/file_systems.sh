# Файловые системы сервера: где подключены, сколько места и inode занято. Нужен
# «Обзору» и «Месту на диске», поэтому скрипт дописывается к их собственным.
# Ничего не меняет, root не нужен. Рассчитан на POSIX sh, BusyBox и GNU.
#
# Перед скриптом приложение ставит строку `patience=…`: сколько секунд ждать одну
# сетевую файловую систему. Все сетевые вместе ждут вдвое дольше: `df`,
# спросивший молчащую, сам не вернётся. Строка `disks_only=yes` убирает из ответа
# файловые системы в памяти и inode: на сервере с контейнерами таких систем
# десятки, а «Обзор» читается каждые пять секунд и их не показывает.
#
# Каждая строка — слово и поля через табуляцию. Устройство везде записано как
# «старший:младший» из mountinfo, а в путях и именах пробел, табуляция, перевод
# строки и обратная черта остаются восьмеричными кодами, как их пишет ядро.
#
#   mount    устройство, вид, источник, подключённая папка источника, место,
#            «file», если подключён отдельный файл
#   space    устройство, килобайт всего, занято, доступно
#   inodes   устройство, inode всего, занято
#   silent   устройство, которое не ответило в срок или не спрошено
#
# Служебных систем ядра и слоёв контейнеров в ответе нет: места они не занимают
# или показывают чужое. Подключённое в `/` есть всегда.

# Числа из ответа df: $1 слово, $2 устройство, $3 сколько чисел взять. Имя
# источника бывает с пробелами, поэтому числа ищутся по знаку процента за ними.
numbers() {
  awk -v word="$1" -v device="$2" -v count="$3" '
    NR > 1 && !found {
      for (i = 5; i <= NF; i++) {
        if ($i !~ /^([0-9]+%|-)$/ || $(i-1) !~ /^[0-9]+$/ || $(i-2) !~ /^[0-9]+$/ || $(i-3) !~ /^[0-9]+$/) continue
        line = word "\t" device "\t" $(i-3) "\t" $(i-2)
        if (count > 2) line = line "\t" $(i-1)
        print line
        found = 1
        break
      }
    }
    END { exit !found }'
}

# Спрашивает df о пути: $1 устройство, $2 путь, дальше команда, которая следит за
# сроком, если он есть. Код 124 и 137 — срок вышел.
ask() {
  device=$1 path=$2; shift 2
  answer=$("$@" df -Pk "$path" 2>/dev/null)
  code=$?
  case $code in 124 | 137 | 143) return 1 ;; esac
  printf '%s\n' "$answer" | numbers space "$device" 3 || return 0
  [ -z "$disks_only" ] || return 0
  answer=$("$@" df -Pi "$path" 2>/dev/null) && printf '%s\n' "$answer" | numbers inodes "$device" 2
  return 0
}

# Срок держит timeout. KILL — потому что ждущий сеть процесс слушает только его.
guard=
if timeout -s KILL 1 true 2>/dev/null; then guard=yes; fi
spent=0
asked=' '
# Подключённое последним закрывает прежнее на том же месте.
awk -v disks_only="$disks_only" '
  {
    for (i = 7; i < NF; i++) if ($i == "-") break
    type = $(i+1)
    if ($5 != "/") {
      if (type ~ /^(overlay|aufs|proc|sysfs|devtmpfs|devpts|mqueue|cgroup2?|debugfs|tracefs|securityfs|selinuxfs|smackfs|pstore|bpf|configfs|binfmt_misc|nsfs|hugetlbfs|autofs|efivarfs|fusectl|rpc_pipefs|nfsd|ramfs|fuse\.(lxcfs|portal|gvfsd-fuse))$/) next
      if (disks_only && type == "tmpfs") next
      if ($5 == "/dev" || $5 ~ /^\/(proc|sys)\//) next
    }
    if (!($5 in line)) order[++count] = $5
    line[$5] = $3 "\t" type "\t" $(i+2) "\t" $4 "\t" $5
  }
  END { for (i = 1; i <= count; i++) print line[order[i]] }
' /proc/self/mountinfo 2>/dev/null | while IFS='	' read -r device type source folder place; do
  # printf понимает коды ядра; знак процента для него особый, а буква в конце
  # не даёт подстановке срезать перевод строки.
  case $place in
    *\\*) path=$(printf "$(printf '%s' "$place" | sed 's/%/%%/g')x"); path=${path%x} ;;
    *) path=$place ;;
  esac
  case $type in
    nfs | nfs4 | cifs | smb3 | smbfs | ceph | glusterfs | 9p | afs | lustre | beegfs | virtiofs | fuse | fuse.*) network=yes ;;
    *) network= ;;
  esac
  shape=
  if [ -z "$network" ] && [ ! -d "$path" ]; then shape=file; fi
  printf 'mount\t%s\t%s\t%s\t%s\t%s\t%s\n' "$device" "$type" "$source" "$folder" "$place" "$shape"
  case $asked in *" $device "*) continue ;; esac
  asked="$asked$device "
  if [ -z "$network" ] || [ -z "$guard" ]; then
    ask "$device" "$path"
  elif [ "$spent" -ge $((patience * 2)) ]; then
    printf 'silent\t%s\n' "$device"
  elif ! ask "$device" "$path" timeout -s KILL "$patience"; then
    spent=$((spent + patience))
    printf 'silent\t%s\n' "$device"
  fi
done 2>/dev/null
