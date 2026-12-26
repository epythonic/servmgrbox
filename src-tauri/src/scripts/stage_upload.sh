# Кладёт новое содержимое файла в закрытый каталог рядом с целью. Стоит перед
# replace_file.sh, который его проверит и подменит цель. Нужен для файлов,
# которые может менять только root: загрузка по SFTP идёт от имени пользователя
# соединения.
#
#   TARGET EXPECT VERIFY NEWMODE    слова replace_file.sh; содержимое — на stdin
#
# Каталог цели должен принадлежать root: в папку, которой управляет другой
# пользователь, отсюда писать нельзя. Код 11 — каталог не создан, ничего не
# изменено.
umask 077
place=$(dirname "$1")
if [ "$(stat -Lc %u "$place" 2>/dev/null)" != 0 ]; then
  echo "The directory of the file does not belong to root" >&2
  exit 16
fi
# Имя с точкой: программы, которые читают всю папку настроек, его пропускают.
staged=$(mktemp -d "$place/.servmgrbox-XXXXXX") || exit 11
cat > "$staged/upload.servmgrbox"
set -- "$1" "$staged" "$2" "$3" auto "$4"
