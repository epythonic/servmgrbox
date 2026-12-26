# Признаки, которые читаются раз в полчаса: исправления безопасности и нужна ли
# перезагрузка. Перед ним стоят package_common.sh, package_upgrades.sh и
# reboot_need.sh. Ничего не меняет, root не нужен.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части: manager («apt», «apk», имя другого менеджера или пусто), части
# package_upgrades и security_sources, now (часы сервера, секунды Unix), части
# reboot_need и end. Код выхода 0.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

part manager
echo "$manager"
package_upgrades
security_sources
part now
date +%s
reboot_need
part end
exit 0
