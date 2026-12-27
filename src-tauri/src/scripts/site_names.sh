# Имена сайтов из действующих настроек nginx и Apache. Ничего не меняет и
# настройки не проверяет. Рассчитан на POSIX sh, BusyBox и GNU.
#
#   MARK    метка строк, делящих вывод на части (script_output.rs)
#
# Начинает с главного файла и идёт по include, поэтому отключённый сайт, файл
# которого лежит рядом, в вывод не попадает. Содержимого файлов не печатает: в
# них бывают пароли и ключи. Наружу выходит только то, что стоит в server_name,
# ServerName и ServerAlias и состоит из знаков имени узла; выражения и
# переменные пропущены. Условия Apache (IfModule, IfDefine) не вычисляются.
#
#   MARK nginx, MARK apache   имена, по одному в строке; части нет, если
#                             программы или её настроек на сервере нет
#   MARK nginx-unread, MARK apache-unread
#                             сколько подключённых файлов не прочитать
#   MARK cut                  файлов больше предела, прочитаны не все
#   MARK end
#
# Код выхода 0; 64 — неверная метка.
mark=$1
case "$mark" in ''|*[!A-Za-z0-9]*) echo 'Invalid mark' >&2; exit 64 ;; esac
LC_ALL=C
export LC_ALL
PATH=$PATH:/usr/local/sbin:/usr/sbin:/sbin:/usr/local/nginx/sbin:/usr/local/openresty/nginx/sbin:/usr/local/apache2/bin
nl='
'
# Сколько файлов прочитать у обеих программ вместе.
room=1000
cut=

# nginx_words: из файла nginx на входе — «N имя» и «I образец»
nginx_words() {
  awk '
    function close_word() {
      if (!started) return
      count++
      if (count == 1) first = word
      else if (first == "server_name") { if (word ~ /^[A-Za-z0-9*._-]+$/ && word != "_") print "N " word }
      else if (first == "include" && count == 2) print "I " word
      word = ""; started = 0
    }
    function close_statement() { close_word(); count = 0; first = "" }
    {
      rest = $0
      while (rest != "") {
        # Внутри *_by_lua_block стоит программа: важны только парные скобки, а в
        # её строках и комментариях скобки ничего не значат.
        if (depth > 0) {
          at = match(rest, /[{}"\047]|--/)
          if (!at) break
          sign = substr(rest, at, 1)
          rest = substr(rest, at + 1)
          if (sign == "-") break
          if (sign == "{") depth++
          else if (sign == "}") depth--
          else {
            while (at = sign == "\"" ? match(rest, /["\\]/) : match(rest, /[\047\\]/)) {
              if (substr(rest, at, 1) == sign) break
              rest = substr(rest, at + 2)
            }
            rest = at ? substr(rest, at + 1) : ""
          }
          continue
        }
        if (quote != "") {
          at = quote == "\"" ? match(rest, /["\\]/) : match(rest, /[\047\\]/)
          if (!at) { word = word rest; break }
          word = word substr(rest, 1, at - 1)
          if (substr(rest, at, 1) == "\\") { word = word substr(rest, at + 1, 1); rest = substr(rest, at + 2) }
          else { quote = ""; rest = substr(rest, at + 1) }
          continue
        }
        at = match(rest, /[ \t\r;{}\\"\047#]/)
        if (!at) { word = word rest; started = 1; break }
        if (at > 1) { word = word substr(rest, 1, at - 1); started = 1 }
        sign = substr(rest, at, 1)
        rest = substr(rest, at + 1)
        if (sign == ";" || sign == "}") close_statement()
        else if (sign == "{") {
          # ${имя} — переменная внутри слова, а не начало блока.
          if (word ~ /\$$/) { at = index(rest, "}"); word = word "{" substr(rest, 1, at); rest = substr(rest, at + 1); continue }
          close_word()
          if (first ~ /_by_lua_block$/) depth = 1
          count = 0; first = ""
        }
        else if (sign == "\\") { word = word sign substr(rest, 1, 1); rest = substr(rest, 2); started = 1 }
        else if (sign == "#") { if (!started) break; word = word sign }
        else if (sign == "\"" || sign == "\047") { if (started) word = word sign; else { quote = sign; started = 1 } }
        else close_word()
      }
      if (quote == "" && depth == 0) close_word()
    }'
}

# apache_words: из файла Apache на входе — «N имя», «I образец» и «R папка»
apache_words() {
  awk '
    function name(text) {
      sub(/^[A-Za-z]+:\/\//, "", text)
      sub(/:[0-9]+$/, "", text)
      if (text ~ /^[A-Za-z0-9*._-]+$/) print "N " text
    }
    {
      line = held $0
      held = ""
      sub(/\r$/, "", line)
      if (line ~ /\\$/) { held = substr(line, 1, length(line) - 1) " "; next }
      sub(/^[ \t]+/, "", line)
      if (tolower(line) !~ /^(servername|serveralias|serverroot|include|includeoptional)[ \t]/) next
      count = 0
      while (line != "") {
        sign = substr(line, 1, 1)
        if (sign == "\"" || sign == "\047") { line = substr(line, 2); at = index(line, sign) }
        else at = match(line, /[ \t]/)
        if (!at) at = length(line) + 1
        words[++count] = substr(line, 1, at - 1)
        line = substr(line, at + 1)
        sub(/^[ \t]+/, "", line)
      }
      if (count < 2) next
      directive = tolower(words[1])
      if (directive == "servername") name(words[2])
      else if (directive == "serveralias") for (i = 2; i <= count; i++) name(words[i])
      else if (directive == "serverroot") print "R " words[2]
      else print "I " words[2]
    }'
}

# hidden PATTERN: не открывается ли папка, в которой искали файлы
hidden() {
  near=${1%/*}
  folder=$near
  while [ -n "$folder" ] && [ ! -e "$folder" ]; do folder=${folder%/*}; done
  [ -n "$folder" ] || folder=/
  [ -d "$folder" ] || return 1
  [ -x "$folder" ] || return 0
  # Список папки нужен только образцу; известный файл открывается и без него.
  case "$1" in *[*?[]*) [ "$folder" = "$near" ] && [ ! -r "$folder" ] ;; *) return 1 ;; esac
}

# add PATTERN: ставит в очередь файлы, на которые указывает include
add() {
  pattern=$1
  case "$pattern" in /*) ;; *) pattern=$base/$pattern ;; esac
  matched=
  IFS=
  set +f
  # shellcheck disable=SC2086 # образец разворачивает оболочка, на слова он не делится
  for path in $pattern; do
    # Ссылка, за которой ничего не видно, — тоже непрочитанный файл.
    if [ -e "$path" ] || [ -L "$path" ]; then matched=1; queue="$queue$path$nl"; fi
  done
  set -f
  IFS=$nl
  if [ -z "$matched" ] && hidden "$pattern"; then unread=$((unread + 1)); fi
}

# walk PROGRAM FILE BASE: печатает имена, найденные от главного файла
walk() {
  program=$1
  base=$3
  seen=$nl
  queue=
  unread=0
  printf '%s %s\n' "$mark" "$program"
  set -f
  IFS=$nl
  add "$2"
  while [ -n "$queue" ]; do
    file=${queue%%"$nl"*}
    queue=${queue#*"$nl"}
    case "$seen" in *"$nl$file$nl"*) continue ;; esac
    seen="$seen$file$nl"
    if [ "$room" -le 0 ]; then cut=1; break; fi
    room=$((room - 1))
    if [ -d "$file" ]; then
      # Include Apache берёт папку целиком, nginx папок не читает.
      if [ "$program" = apache ]; then add "$file/*"; fi
      continue
    fi
    # Канал или устройство под именем настроек остановили бы чтение навсегда.
    if [ ! -f "$file" ] && [ "$file" != /dev/null ]; then unread=$((unread + 1)); continue; fi
    if [ ! -r "$file" ] || ! words=$("${program}_words" < "$file"); then unread=$((unread + 1)); continue; fi
    for word in $words; do
      case "$word" in
        'N '*) printf '%s\n' "${word#N }" ;;
        'I '*) add "${word#I }" ;;
        'R '*) base=${word#R } ;;
      esac
    done
  done
  set +f
  unset IFS
  printf '%s %s-unread\n%s\n' "$mark" "$program" "$unread"
}

if command -v nginx >/dev/null 2>&1; then
  # -V печатает, с чем nginx собран, и настроек не читает.
  main=$(nginx -V 2>&1 | sed -n 's/.*--conf-path=\([^ ]*\).*/\1/p' | sed -n 1p)
  main=${main:-/etc/nginx/nginx.conf}
  if [ -e "$main" ] || hidden "$main"; then walk nginx "$main" "${main%/*}"; fi
fi
if command -v apache2 >/dev/null 2>&1 || command -v httpd >/dev/null 2>&1; then
  for main in /etc/apache2/apache2.conf /etc/httpd/conf/httpd.conf /etc/apache2/httpd.conf /usr/local/apache2/conf/httpd.conf; do
    if [ -e "$main" ] || hidden "$main"; then
      base=${main%/*}
      walk apache "$main" "${base%/conf}"
      break
    fi
  done
fi
if [ -n "$cut" ]; then printf '%s cut\n' "$mark"; fi
printf '%s end\n' "$mark"
