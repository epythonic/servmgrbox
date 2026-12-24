# Почему не удалось записать файл ключей. Запускается после отказа, от
# подключённого пользователя, и ничего не меняет.
#
#   FILE SIZE
#
# Печатает одно слово:
#   full    на файловой системе не хватает места для SIZE байтов;
#   closed  писать нельзя ни в файл, ни в его каталог (права или файловая
#           система только для чтения);
#   open    ни того ни другого не видно.
#
# Рассчитан на POSIX sh.
file=$1
size=$2
case $size in '' | *[!0-9]*) echo "wrong size" >&2; exit 64 ;; esac
# Каталога может ещё не быть: тогда важен тот, в котором он появится.
folder=${file%/*}
while [ -n "$folder" ] && [ ! -d "$folder" ]; do folder=${folder%/*}; done
folder=${folder:-/}

if [ ! -w "$folder" ] && [ ! -w "$file" ]; then echo closed; exit 0; fi
# Кроме самого файла место нужно каталогу загрузки: отсюда запас.
needed=$((size / 1024 + 8))
if df -Pk "$folder" 2>/dev/null | awk -v needed="$needed" \
  'NR == 2 { full = ($4 + 0 < needed) } END { exit !full }'; then
  echo full
elif df -Pi "$folder" 2>/dev/null | awk \
  'NR == 2 { full = ($2 + 0 > 0 && $4 == "0") } END { exit !full }'; then
  # Место есть, но кончились записи о файлах.
  echo full
else
  echo open
fi
exit 0
