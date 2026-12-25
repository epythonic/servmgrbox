# Изменение одной учётной записи или группы.
#
#   lock NAME UID               закрыть вход: и по паролю, и сроком записи
#   unlock NAME UID             вернуть вход; поле пароля пустым не остаётся
#   password NAME UID           новый пароль; stdin — строка «имя:пароль»;
#                               stdout «closed», если блокировка осталась
#   shell NAME UID OLD NEW      сменить оболочку OLD на NEW; пустое поле — /bin/sh
#   create-group NAME           создать обычную группу
#   delete-group NAME GID       удалить группу
#
# UID, GID и OLD — то, что видел пользователь: другое на сервере значит, что
# запись успела измениться.
#
# Коды выхода: 0 готово; 10 запись не та, что была показана; 11 такой нет;
# 12 отказ, ничего не изменено (stdout: «refused ПРИЧИНА ЦЕЛЬ», stderr — ответ
# программы). Что стало со входом, приложение узнаёт, прочитав состояние заново.
# Скрипт рассчитан на root, POSIX sh, BusyBox и GNU.
PATH=$PATH:/usr/sbin:/sbin
mode=$1
name=$2
known=$3

# has COMMAND: есть ли такая программа
has() { command -v "$1" >/dev/null 2>&1; }
# refuse REASON TARGET [MESSAGE]: отказаться, ничего не изменив
refuse() {
  printf 'refused %s %s\n' "$1" "$2"
  [ -z "$3" ] || printf '%s\n' "$3" >&2
  exit 12
}
# line FILE: строка записи или группы из местного файла
line() { NAME=$name awk -F: '$1 == ENVIRON["NAME"] { print; exit }' "/etc/$1"; }
# base FILE: база целиком, вместе с сетевыми записями
base() { if has getent; then getent "$1"; else cat "/etc/$1"; fi; }
# known_id FILE: сверить номер записи с показанным
known_id() {
  entry=$(line "$1")
  if [ -z "$entry" ]; then
    [ -z "$(base "$1" | NAME=$name awk -F: '$1 == ENVIRON["NAME"]')" ] || refuse isNetwork "$name"
    exit 11
  fi
  [ "$(printf '%s\n' "$entry" | cut -d: -f3)" = "$known" ] || exit 10
}
# word: что стоит в поле пароля: bare, locked, empty или other
word() {
  case $(line shadow | cut -d: -f2) in
    '') echo empty ;;
    '!'*[!!]*) echo locked ;;
    '!'*) echo bare ;;
    *) echo other ;;
  esac
}
# star: поле, которому не равен ни один пароль, но которое sshd не считает
# блокировкой: вход по ключу открыт
star() { printf '%s:*\n' "$name" | chpasswd -e 2>&1; }
# close_password: поставить перед паролем «!»
close_password() {
  if has usermod; then usermod -L "$name" 2>&1; else passwd -l "$name" 2>&1; fi
}

case $mode in
  lock)
    known_id passwd
    [ "$known" -ne 0 ] || refuse isRoot "$name"
    has usermod || has passwd || refuse toolMissing "usermod"
    # Без «*» разблокировка не отличила бы закрытую запись от той, которой
    # пароль не задавали.
    [ "$(word)" != bare ] || star >/dev/null
    if [ "$(word)" != locked ]; then message=$(close_password) || refuse rejected "$name" "$message"; fi
    # Одного «!» мало: sshd с PAM пускает по ключу мимо него.
    if has usermod; then message=$(usermod -e 1 "$name" 2>&1) || refuse rejected "$name" "$message"; fi
    ;;
  unlock)
    known_id passwd
    if has usermod; then
      message=$(usermod -e '' "$name" 2>&1) || refuse rejected "$name" "$message"
    elif [ -n "$(line shadow | cut -d: -f8)" ]; then
      refuse toolMissing "usermod"
    fi
    case $(word) in
      locked)
        if has usermod; then message=$(usermod -U "$name" 2>&1); else message=$(passwd -u "$name" 2>&1); fi ||
          refuse rejected "$name" "$message" ;;
      bare|empty) message=$(star) || refuse rejected "$name" "$message" ;;
    esac
    [ "$(word)" != empty ] || star >/dev/null
    ;;
  password)
    known_id passwd
    has chpasswd || refuse toolMissing "chpasswd"
    before=$(word)
    fields=$(line shadow; line passwd)
    message=$(chpasswd 2>&1) || refuse rejected "$name" "$message"
    # Соль у нового хеша своя, поэтому прежнее поле значит, что пароль не сменён.
    [ "$(line shadow; line passwd)" != "$fields" ] || refuse notApplied "$name" "$message"
    # chpasswd снимает «!» вместе со старым паролем: блокировку ставим снова.
    if [ "$before" = locked ]; then close_password >/dev/null; echo closed; fi
    ;;
  shell)
    known_id passwd
    [ "$(printf '%s\n' "$entry" | cut -d: -f7)" = "$4" ] || exit 10
    # Пустое поле бывает прежним значением: откат возвращает и его.
    if [ -n "$5" ]; then
      case $5 in /*[!/]) ;; *) refuse badShell "$5" ;; esac
      { [ -f "$5" ] && [ -x "$5" ]; } || refuse shellMissing "$5"
    fi
    if has usermod; then message=$(usermod -s "$5" "$name" 2>&1)
    elif has chsh; then message=$(chsh -s "$5" "$name" 2>&1)
    else refuse toolMissing "usermod"
    fi
    [ "$(line passwd | cut -d: -f7)" = "$5" ] || refuse rejected "$name" "$message"
    ;;
  create-group)
    [ -z "$(base group | NAME=$name awk -F: '$1 == ENVIRON["NAME"]')" ] || refuse nameTaken "$name"
    if has groupadd; then message=$(groupadd "$name" 2>&1)
    elif has addgroup; then message=$(addgroup "$name" 2>&1)
    else refuse toolMissing "groupadd"
    fi
    [ -n "$(line group)" ] || refuse rejected "$name" "$message"
    ;;
  delete-group)
    known_id group
    [ "$known" -ne 0 ] || refuse isRoot "$name"
    users=$(base passwd | GID=$known awk -F: '$4 == ENVIRON["GID"] { print $1 }' | paste -s -d , -)
    [ -z "$users" ] || refuse primaryGroup "$users"
    if has groupdel; then message=$(groupdel "$name" 2>&1)
    elif has delgroup; then message=$(delgroup "$name" 2>&1)
    else refuse toolMissing "groupdel"
    fi
    [ -z "$(line group)" ] || refuse rejected "$name" "$message"
    ;;
  *) refuse rejected "$mode" ;;
esac
exit 0
