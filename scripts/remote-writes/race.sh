# Помощник для сценариев: подмена в заданный момент.
#
#   . /helpers/race.sh
#   race_before stat 1 'ln -sf /etc/shadow /work/d/file'
#   PATH=$RACE_BIN:$PATH sh /scripts/replace_file.sh ...
#   race_fired && echo "подмена выполнена"
#   race_reset
#
# race_before PROGRAM NTH COMMAND ставит в $RACE_BIN обёртку над PROGRAM.
# Перед её NTH-м вызовом выполняется COMMAND, затем управление всегда
# передаётся настоящей программе. Так сценарий воспроизводит гонку без
# расчёта на время и одинаково работает в BusyBox и GNU coreutils.

RACE_DIR=/race
RACE_BIN=$RACE_DIR/bin

# Убирает все обёртки и счётчики.
race_reset() {
  rm -rf "$RACE_DIR"
  mkdir -p "$RACE_BIN"
  # Обёртку может вызвать любой пользователь сценария, и ей нужно оставить
  # отметку о срабатывании.
  chmod 1777 "$RACE_DIR"
  chmod 755 "$RACE_BIN"
}

# Ставит обёртку; см. описание в начале файла.
race_before() {
  race_program=$1
  race_nth=$2
  race_command=$3
  race_real=$(command -v "$race_program") || return 1
  : >"$RACE_DIR/$race_program.count"
  chmod 666 "$RACE_DIR/$race_program.count"
  cat >"$RACE_BIN/$race_program" <<WRAPPER
#!/bin/sh
echo x >>$RACE_DIR/$race_program.count
if [ "\$(wc -l <$RACE_DIR/$race_program.count)" -eq $race_nth ]; then
  : >$RACE_DIR/fired
  $race_command
fi
exec $race_real "\$@"
WRAPPER
  chmod 755 "$RACE_BIN/$race_program"
}

# Истина, если подмена была выполнена.
race_fired() { [ -e "$RACE_DIR/fired" ]; }

race_reset
