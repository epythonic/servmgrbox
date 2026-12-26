# Только автоматические обновления: читается до изменения и после него. Перед ним
# стоят package_common.sh и auto_updates.sh. Ничего не меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части: manager — менеджер пакетов — и части auto_updates.sh. Код выхода 0.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }
part manager
echo "$manager"
if [ "$manager" = apt ]; then auto_updates; fi
exit 0
