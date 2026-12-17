#!/bin/sh
# Optional launcher for the uncompressed Linux binary bundle. No root required.
set -eu
umask 077
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
dest=$data/dev.lattice.omp
entry=$data/applications/dev.lattice.omp.desktop
case "$data" in
  /*) ;;
  *) echo 'Нужен абсолютный путь XDG_DATA_HOME.' >&2; exit 1 ;;
esac
case "$data" in
  *'"'*|*'%'*|*'$'*|*'\'*|*'`'*|*'
'*) echo 'Неподдерживаемые символы в XDG_DATA_HOME. Можно запустить lattice напрямую.' >&2; exit 1 ;;
esac
if [ ! -f "$here/lattice" ] || [ ! -f "$here/lattice.svg" ]; then
  echo 'Запусти этот скрипт из распакованного архива для Linux.' >&2
  exit 1
fi
if [ -e "$dest" ] || [ -e "$entry" ] || [ -L "$dest" ] || [ -L "$entry" ]; then
  echo "Установка отменена: $dest или $entry уже существует." >&2
  exit 1
fi
mkdir -p "$data/applications"
mkdir "$dest"
install -m 755 "$here/lattice" "$dest/lattice"
install -m 644 "$here/lattice.svg" "$dest/lattice.svg"
for note in README.md THIRD-PARTY-NOTICES.txt RUST-LICENSES.txt; do
  if [ -f "$here/$note" ]; then install -m 644 "$here/$note" "$dest/$note"; fi
done
set -C
cat > "$entry" <<END
[Desktop Entry]
Type=Application
Name=Lattice
GenericName=Oh My Pi client
Comment=Графический клиент Oh My Pi
Exec="$dest/lattice"
Icon=$dest/lattice.svg
StartupWMClass=dev.lattice.omp
Terminal=false
Categories=Development;
END
echo "Готово. Найди Lattice в меню приложений."
printf '%s\n' "$dest" "$entry"
