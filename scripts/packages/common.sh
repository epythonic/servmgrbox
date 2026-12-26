# Общее для сценариев пакетов: запуск серверных скриптов так, как это делает
# приложение, и проверки. Подключается из apt-scenarios.sh и apk-scenarios.sh.
S=/scripts
failed=0
export LC_ALL=C
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s: %s\n' "$1" "$2"; failed=1; }
# expect NAME WANTED ACTUAL: сравнить ожидаемое с полученным
expect() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "wanted [$2], got [$3]"; fi; }
# has_line NAME LINE FILE: есть ли в файле ровно такая строка
has_line() { if grep -qxF -- "$2" "$3"; then ok "$1"; else bad "$1" "no line [$2]"; fi; }
# no_line NAME PATTERN FILE: нет ли в файле строки по шаблону
no_line() { if grep -q -- "$2" "$3"; then bad "$1" "found [$(grep -m1 -- "$2" "$3")]"; else ok "$1"; fi; }
# section NAME FILE: часть вывода скрипта без метки
section() { awk -v name="MM $1" '/^MM / { on = ($0 == name); next } on && $0 != ""' "$2"; }
# script NAME: скрипт вместе с общей частью, как его собирает приложение
script() {
  cat "$S/package_common.sh"
  if [ "$1" = state ]; then cat "$S/package_upgrades.sh" "$S/reboot_need.sh"; fi
  cat "$S/package_$1.sh"
}
# state: состояние от обычного пользователя, ответ в /tmp/state
state() { script state > /tmp/run.sh; su -s /bin/sh nobody -c 'sh -s -- MM < /tmp/run.sh' > /tmp/state 2>/tmp/err; }
# row PACKAGE: версия и состояние установленного пакета
row() { section installed /tmp/state | awk -F '\t' -v name="$1" '$1 == name { print $3, $4 }' | sed 's/ *$//'; }
# plan KIND [NAME]: план от обычного пользователя: ответ в /tmp/plan, печатает
# строки плана через «;»
plan() {
  script plan > /tmp/run.sh
  su -s /bin/sh nobody -c "sh -s -- MM $1 $2 < /tmp/run.sh" > /tmp/plan 2>/tmp/err
  section lines /tmp/plan | tee /tmp/shown | paste -s -d ';' -
}
# change KIND [NAME] < LINES: изменение по показанному плану: ответ в
# /tmp/change, печатает код выхода
change() { script change > /tmp/change.sh; sh /tmp/change.sh MM "$1" "$2" > /tmp/change 2>/tmp/err; echo $?; }
# plan_over PROGRAM KIND [NAME]: план по соединению, которое держит программа с
# таким именем; ответ в /tmp/plan
plan_over() {
  script plan > /tmp/run.sh
  printf '#!/bin/sh\nsh -s -- MM %s < /tmp/run.sh\nexit\n' "$2 $3" > "/usr/sbin/$1"
  chmod 755 "/usr/sbin/$1"
  "/usr/sbin/$1" > /tmp/plan 2>/tmp/err
  rm "/usr/sbin/$1"
}
# agreed KIND [NAME]: план и согласие с ним
agreed() { plan "$1" "$2" > /dev/null; change "$1" "$2" < /tmp/shown; }
