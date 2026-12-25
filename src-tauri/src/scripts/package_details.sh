# Сведения об одном пакете словами менеджера. Перед ним стоит package_common.sh.
# Ничего не меняет, root не нужен.
#
#   NAME    имя пакета
#
# Код выхода 0 и тогда, когда пакета нет: у apk код ничего об этом не говорит.
case $manager in
  apt) apt-cache show --no-all-versions -- "$1" 2>/dev/null ;;
  apk) apk info -a -- "$1" 2>/dev/null ;;
esac
exit 0
