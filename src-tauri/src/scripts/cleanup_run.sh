# Чистит журнал systemd или скачанные файлы пакетов. Перед ним стоят
# package_common.sh и cleanup_common.sh. Нужен root.
#
#   MARK journal MEGABYTES   удалять старые файлы журнала, пока он больше
#   MARK packages            удалить скачанные файлы пакетов
#
# Каждая строка ответа начинается с метки:
#
#   refused busy ПРОГРАММА   ничего не сделано: менеджер пакетов работает
#   refused absent           чистить нечего: такого журнала или папки нет
#   before КИЛОБАЙТЫ         занято до очистки
#   after КИЛОБАЙТЫ          занято после неё
#   code КОД                 ответ программы; её слова — в stderr
#
# Код выхода 0. Списки пакетов не трогаются: без них «Пакеты» остались бы без
# данных.
mark=$1
kind=$2
keep=${3:-}
says() { printf '%s %s\n' "$mark" "$*"; }

# size: занятое тем, что чистится; ничего, если его нет
size() {
  if [ "$kind" = journal ]; then journal_size; return; fi
  folder=$(download_folder)
  if [ -n "$folder" ]; then taken "$folder"; fi
}

if [ "$kind" = packages ]; then
  busy=$(work)
  case $busy in 'busy '*) says refused "$busy"; exit 0 ;; esac
fi
before=$(size)
if [ -z "$before" ]; then says refused absent; exit 0; fi
says before "$before"
case $kind-$manager in
  # Журнал удаляется целыми файлами. С --rotate под удаление попал бы и файл, в
  # который идёт запись, а в нём самые новые записи.
  journal-*) journalctl --vacuum-size="${keep}M" >&2 ;;
  packages-apt) apt-get clean >&2 ;;
  # purge удалил бы и пакеты, без которых не загрузится Alpine, работающий из
  # памяти.
  packages-apk) apk cache clean >&2 ;;
  *) false ;;
esac
code=$?
says after "$(size)"
says code "$code"
exit 0
