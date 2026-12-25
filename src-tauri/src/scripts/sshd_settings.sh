# Настройки sshd, какими они действуют для одного пользователя с учётом блоков
# Match. Выполняется от root: без ключей сервера sshd на вопрос не отвечает.
#
#   MARK USER [CLIENT_ADDRESS SERVER_ADDRESS SERVER_PORT]
#
# Ответ делится на части строками «MARK, пробел, имя части» (script_output.rs):
#
#   settings  «слово значение» по строке, как их печатает `sshd -T`;
#   failed    вместо настроек: что ответила программа;
#   password  есть ли у пользователя действующий пароль: set, none или unknown.
#
# Показан файл настроек. Работающий sshd мог его ещё не перечитать.
# Код выхода 0 в обоих случаях: другой код означает, что не дали права root.
# Ничего не меняет. Рассчитан на POSIX sh.
mark=$1
user=$2
client=$3
server=$4
port=$5
part() { printf '%s %s\n' "$mark" "$1"; }

# Обычно sshd лежит в каталоге, которого у пользователя нет в PATH.
PATH=$PATH:/usr/sbin:/usr/local/sbin:/sbin
who=user=$user
# Блоки Match бывают и по адресу. Имя клиента sshd без UseDNS не выясняет и
# сверяет вместо него адрес.
[ -z "$client" ] || who=$who,addr=$client,host=$client
[ -z "$server" ] || who=$who,laddr=$server,lport=$port

if ! command -v sshd >/dev/null; then
  part failed
  echo "sshd was not found"
elif answer=$(sshd -T -C "$who" 2>&1); then
  part settings
  printf '%s\n' "$answer"
else
  part failed
  printf '%s\n' "$answer"
fi

part password
# В поле лежит хеш пароля: наружу выходит только слово. Пустое поле и поле,
# начатое с «!» или «*», входа по паролю не дают.
{ getent shadow "$user" || cat /etc/shadow; } 2>/dev/null | user=$user awk -F: '
  $1 == ENVIRON["user"] && !found {
    found = 1
    if ($2 == "" || $2 ~ /^[!*]/) print "none"; else print "set"
  }
  END { if (!found) print "unknown" }'
exit 0
