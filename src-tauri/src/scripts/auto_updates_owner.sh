# Какой файл настроек APT определяет значение. Нужен, когда записанное
# приложением не подействовало. Ничего не меняет, кроме своего временного файла;
# root не нужен.
#
#   NAME    имя настройки, например APT::Periodic::Unattended-Upgrade
#
# Печатает путь файла; ничего, если значение не задано нигде. Файлы читаются в том
# же порядке, что у APT: папка по именам, затем apt.conf. Каждый читает сам APT:
# запись в них бывает и вложенной, и в одну строку. Копии вроде 99local.bak APT
# пропускает: он берёт имена без точки и с окончанием .conf.
LC_ALL=C
export LC_ALL
only=$(mktemp) || exit 1
trap 'rm -f "$only"' EXIT
owner=
for file in /etc/apt/apt.conf.d/* /etc/apt/apt.conf; do
  [ -f "$file" ] || continue
  case ${file#/etc/apt/} in
    apt.conf) ;;
    apt.conf.d/*[!A-Za-z0-9_:.-]*) continue ;;
    *.conf) ;;
    apt.conf.d/*.*) continue ;;
  esac
  printf 'Dir::Etc::main "%s";\nDir::Etc::parts "/nonexistent";\n' "$file" > "$only"
  if [ -n "$(APT_CONFIG=$only apt-config shell value "$1" 2>/dev/null)" ]; then owner=$file; fi
done
[ -z "$owner" ] || printf '%s\n' "$owner"
exit 0
