# Обновление списков репозиториев. Перед ним стоит package_common.sh. Нужен
# root. Пакеты не меняет.
#
# Коды выхода: 0 загружено всё; 1 загружено не всё или ничего (ответ менеджера
# в stdout и stderr); 12 отказ (stdout: «refused busy ПРОГРАММА»).
now=$(work)
case $now in busy*) printf 'refused busy %s\n' "${now#busy }"; exit 12 ;; esac
case $manager in
  # Без этой настройки APT отвечает успехом, когда репозиторий недоступен.
  apt) apt-get -q -o APT::Update::Error-Mode=any update </dev/null || exit 1 ;;
  apk) apk update </dev/null || exit 1 ;;
  *) exit 1 ;;
esac
exit 0
