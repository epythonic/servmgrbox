# Сценарии command_run.sh: вывод, исход, фон и остановка сохранённой команды.
# Идут внутри одноразового контейнера; запускает их scripts/test-commands.sh.
failed=0
# expect WHAT WANTED GOT: сверяет ответ с ожидаемым
expect() {
  if [ "$2" = "$3" ]; then echo "  ok    $1"; else echo "  FAIL  $1: wanted [$2], got [$3]"; failed=1; fi
}
# within WHAT SECONDS: последний запуск уложился в срок
within() {
  if [ "$took" -le "$2" ]; then echo "  ok    $1"; else echo "  FAIL  $1: it took $took s"; failed=1; fi
}
# feed SECONDS [WORD]: через столько секунд посылает слово и держит ввод открытым
feed() { sleep "$1"; [ -z "$2" ] || echo "$2"; sleep "${3:-0}"; }
# run TEXT: выполняет команду так, как её запускает приложение; связь — stdin
run() {
  began=$(date +%s)
  # Загрузчик приложения читает оба текста из stdin; здесь они уже в файлах.
  work=$1 script=$(cat /scripts/command_run.sh) sh -c 'eval "$script"' script MARK >/tmp/out 2>/tmp/err
  took=$(($(date +%s) - began))
}
# output: что напечатала команда, до первого слова обёртки
output() { awk '{ i = index($0, "MARK ") } i { printf "%s", substr($0, 1, i - 1); exit } { print }' /tmp/out; }
# words: слова обёртки через запятую
words() { grep -o 'MARK .*' /tmp/out | cut -c6- | paste -s -d , -; }
# alive TEXT: сколько живых процессов с таким аргументом
alive() {
  number=0
  for line in /proc/[0-9]*/cmdline; do
    { text=$(tr '\0' ' ' < "$line"); } 2>/dev/null || continue
    [ "$text" = "sleep $1 " ] && number=$((number + 1))
  done
  echo "$number"
}

echo "1. outcome"
feed 3 | run 'echo done'
expect "the end of a command" "exit 0,end" "$(words)"
expect "its output" done "$(output)"
expect "a word that the link is alive" "MARK alive" "$(grep -m1 MARK /tmp/err)"
expect "nothing else beside the output" "" "$(grep -v MARK /tmp/err)"
feed 1 | run 'echo before; exit 7'
expect "a code of its own" "exit 7,end" "$(words)"
feed 1 | run 'echo before; kill -9 $$'
expect "a killed command" "exit 137,end" "$(words)"
expect "what it printed is kept" before "$(output)"
feed 1 | run 'no-such-program-here'
expect "an unknown program" "exit 127,end" "$(words)"

echo "2. output"
feed 1 | run 'echo one; echo two >&2; echo three; echo four >&2'
expect "the order of the lines" "one,two,three,four" "$(output | paste -s -d , -)"
feed 1 | run 'printf "no newline"'
expect "a last line without its end" "no newline" "$(output)"
expect "and the words after it" "exit 0,end" "$(words)"
feed 1 | run "$(printf 'cat <<EOF\nit'"'"'s "quoted" $((1 + 1))\nEOF\n')"
expect "quotes and line breaks" "it's \"quoted\" 2" "$(output)"
feed 3 | run 'seq 1 200000'
expect "a large output is whole" "200000 200000" "$(output | wc -l | tr -d ' ') $(output | tail -1)"
feed 1 | run 'cat; echo "code $?"'
expect "no input" "code 0" "$(output)"

echo "3. processes left in the background"
feed 1 | run 'sleep 6.5 & echo started'
expect "the outcome does not wait for them" "exit 0,background 1,end" "$(words)"

echo "4. stopping"
feed 1 stop 6 | run 'sleep 301 & sleep 302'
expect "every process is stopped" "stopped" "$(words | tr , '\n' | grep -E 'stopped|remains')"
expect "and none is left" "0 0" "$(alive 301) $(alive 302)"
feed 1 stop 8 | run "trap '' TERM; echo stubborn; sleep 303; sleep 303"
expect "a process that ignores the request" "stopped" "$(words | tr , '\n' | grep -E 'stopped|remains')"
expect "is gone too" 0 "$(alive 303)"
expect "what it printed is kept" stubborn "$(output)"
feed 1 other 1 | run 'sleep 2; echo finished'
expect "another word stops nothing" finished "$(output)"

echo "5. the link is lost"
rm -f /tmp/kept
: | run 'sleep 2; echo printed; echo more; sleep 1; echo survived > /tmp/kept'
expect "the end of the input stops nothing" survived "$(cat /tmp/kept)"
rm -f /tmp/kept
# Читателя вывода больше нет: команда печатает в пустоту и доходит до конца.
work='for i in 1 2 3 4; do seq 1 20000; sleep 0.5; done; echo survived > /tmp/kept' script=$(cat /scripts/command_run.sh) sh -c 'eval "$script"' script MARK </dev/null 2>/dev/null | head -1 >/dev/null
sleep 4
expect "nor does a closed output" survived "$(cat /tmp/kept 2>/dev/null)"

echo "6. without setsid"
mkdir -p /tmp/bin
for tool in sh cat printf sleep; do ln -sf "$(command -v $tool)" /tmp/bin/$tool; done
script=$(cat /scripts/command_run.sh) work='echo ran' /bin/sh -c 'PATH=/tmp/bin; eval "$script"' script MARK >/tmp/out 2>/tmp/err </dev/null
expect "the command is not run" "nosetsid,end" "$(words)"
expect "and prints nothing" "" "$(output)"

exit $failed
