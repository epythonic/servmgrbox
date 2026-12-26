# Изменение пакетов по плану, с которым согласился пользователь. Перед ним стоит
# package_common.sh. Нужен root.
#
#   MARK KIND [NAME]    KIND — слово функции simulate; на stdin — строки плана
#                       из части lines скрипта package_plan.sh
#
# План строится заново и сравнивается с показанным: другой — отказ. Дальше
# менеджер работает до конца, даже если соединение оборвётся.
#
# Коды выхода: 0 менеджер отработал, что получилось — видно по состоянию
# пакетов; 12 отказ, ничего не изменено (stdout: «refused ПРИЧИНА ЦЕЛЬ»).
#
# Вывод после отказа невозможен, а при работе это ответ менеджера и части:
#
#   code       код менеджера
#   settings   файлы, рядом с которыми он оставил новую версию настроек
mark=$1
kind=$2
name=$3
part() { printf '\n%s %s\n' "$mark" "$1"; }
# refuse REASON [TARGET]: отказаться, ничего не изменив
refuse() {
  printf 'refused %s %s\n' "$1" "$2"
  exit 12
}

shown=$(cat)
now=$(work)
case $now in busy*) refuse busy "${now#busy }" ;; esac
[ "$kind" = finish ] || ! interrupted || refuse interrupted
# Исправления выбираются один раз: ставится ровно то, что сверено с планом. Имена
# пакетов пробелов не содержат.
fixable=
if [ "$manager-$kind" = apt-upgrade-security ]; then
  fixable=$(safe_fixes) || refuse changed
  planned=$(simulate "$kind" $fixable 2>/dev/null | plan_lines)
else
  planned=$(simulate "$kind" "$name" 2>/dev/null | plan_lines)
fi
[ "$planned" = "$shown" ] || refuse changed "$name"

# Оборванный вывод не должен помешать закончить начатое ниже. Обработчик, а не
# запрет сигнала: запрет достался бы и менеджеру, и сценариям пакетов.
trap : HUP PIPE

# settings: время появления и путь каждой новой версии настроек. Не время
# изменения: его dpkg и apk берут из пакета
settings() {
  find /etc -type f \( -name '*.dpkg-dist' -o -name '*.dpkg-new' -o -name '*.apk-new' \) -exec stat -c '%Z %n' {} + 2>/dev/null
}
# apt_get ARGS...: спросить не у кого, поэтому вопросов нет, а изменённые
# администратором настройки остаются прежними
apt_get() {
  DEBIAN_FRONTEND=noninteractive apt-get -y -q \
    -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$@" </dev/null
}
# Удалить непоказанное нельзя, даже если всё изменилось в последний миг.
keep=--no-remove
before=$(settings)
# `Purg` стоит вместо `Remv`, если в настройках APT включено полное удаление.
if printf '%s\n' "$shown" | grep -qE '^(Remv|Purg) '; then keep=; fi
# Названный в команде пакет APT считает поставленным нарочно. Метку «только как
# зависимость» после работы возвращаем тем, у кого она была.
case $manager-$kind in
  apt-upgrade) named=$name ;;
  apt-finish) named=$(damaged) ;;
  apt-upgrade-security) named=$fixable ;;
  *) named= ;;
esac
automatic=
# Имена пакетов пробелов не содержат.
if [ -n "$named" ]; then automatic=$(apt-mark showauto -- $named 2>/dev/null); fi

case $manager-$kind in
  apt-install) apt_get $keep install -- "$name" ;;
  apt-upgrade) apt_get $keep install --only-upgrade -- "$name" ;;
  apt-remove) apt_get remove -- "$name" ;;
  apt-upgrade-all) apt_get --no-remove --with-new-pkgs upgrade ;;
  apt-upgrade-security) apt_get --no-remove install --only-upgrade -- $named ;;
  apt-finish)
    DEBIAN_FRONTEND=noninteractive dpkg --force-confdef --force-confold --configure -a </dev/null
    if [ -n "$named" ]; then apt_get --no-remove -f install --reinstall -- $named
    else apt_get --no-remove -f install; fi
    ;;
  apk-install) apk add -- "$name" </dev/null ;;
  apk-upgrade) apk upgrade -- "$name" </dev/null ;;
  apk-remove) apk del -- "$name" </dev/null ;;
  apk-upgrade-all) apk upgrade </dev/null ;;
  apk-finish) apk fix </dev/null ;;
esac 2>&1
code=$?
if [ -n "$automatic" ]; then apt-mark auto -- $automatic >/dev/null 2>&1; fi

part code
echo "$code"
part settings
settings | while read -r time path; do
  printf '%s\n' "$before" | grep -qxF "$time $path" || printf '%s\n' "$path"
done
exit 0
