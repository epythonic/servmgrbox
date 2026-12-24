# Часы сервера, вид программы cron и, если попросят, системные файлы cron.
#
#   [files]
#
# Первая строка — часы со смещением пояса. Вторая — `busybox` или `other`: от
# этого зависит, как понимаются некоторые расписания (cron_schedule.rs). С
# аргументом `files` дальше идут непустые строки /etc/crontab и /etc/cron.d/*,
# перед каждой — имя файла и табуляция. Нечитаемые файлы пропускаются.
#
# Ничего не меняет. Скрипт рассчитан на POSIX sh.
date +%Y-%m-%dT%H:%M:%S%z
# Ссылка на busybox ненадёжна: в разных сборках она ведёт через посредника.
case $(crontab --help </dev/null 2>&1) in
  *BusyBox*) echo busybox ;;
  *) echo other ;;
esac
[ "$1" = files ] || exit 0
for file in /etc/crontab /etc/cron.d/*; do
  [ -f "$file" ] && [ -r "$file" ] || continue
  # Имя передаётся через окружение: `-v` раскрыл бы в нём обратную косую черту.
  FILE=$file awk 'NF { print ENVIRON["FILE"] "\t" $0 }' "$file"
done
exit 0
