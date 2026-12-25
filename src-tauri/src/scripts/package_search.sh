# Поиск пакетов в репозиториях по имени. Перед ним стоит package_common.sh.
# Ничего не меняет, root не нужен.
#
#   PATTERN    для APT — регулярное выражение, для apk — текст
#
# Вывод — строки менеджера «имя - описание»; у apk имя вместе с версией.
case $manager in
  apt) apt-cache search --names-only -- "$1" ;;
  apk) apk search -v -- "$1" ;;
esac
