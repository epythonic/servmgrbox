# Сколько места могут освободить очистки журнала и файлов пакетов. Перед ним
# стоят package_common.sh и cleanup_common.sh. Ничего не меняет, нужен root.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Части:
#
#   journal   килобайты; части нет, если журнала systemd на сервере нет
#   manager   «apt», «apk», имя другого менеджера или пусто
#   packages  килобайты; части нет, если скачанное не хранится или менеджер не
#             поддержан
#
# Код выхода 0.
mark=$1
part() { printf '%s %s\n' "$mark" "$1"; }

size=$(journal_size)
if [ -n "$size" ]; then
  part journal
  echo "$size"
fi
part manager
echo "$manager"
folder=$(download_folder)
if [ -n "$folder" ]; then
  part packages
  taken "$folder"
fi
part end
exit 0
