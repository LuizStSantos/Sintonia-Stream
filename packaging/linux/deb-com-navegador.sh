#!/usr/bin/env bash
# Põe a pasta navegador/ (entrada Navegador: o auxiliar com o Chromium) dentro
# de um .deb já gerado pelo cargo-deb, em /usr/lib/sintonia-stream/navegador,
# e atualiza o tamanho instalado e os md5sums.
#
# Uso: deb-com-navegador.sh <arquivo.deb> <pasta-navegador>
set -euo pipefail
DEB="$1"
NAV="$2"
[ -x "$NAV/sintonia-navegador" ] || { echo "auxiliar não encontrado em $NAV" >&2; exit 1; }
RAIZ="$(mktemp -d)"
trap 'rm -rf "$RAIZ"' EXIT
dpkg-deb -R "$DEB" "$RAIZ"
mkdir -p "$RAIZ/usr/lib/sintonia-stream"
cp -R "$NAV" "$RAIZ/usr/lib/sintonia-stream/navegador"
find "$RAIZ/usr/lib/sintonia-stream/navegador" -type d -exec chmod 755 {} +
find "$RAIZ/usr/lib/sintonia-stream/navegador" -type f -exec chmod 644 {} +
chmod 755 "$RAIZ/usr/lib/sintonia-stream/navegador/sintonia-navegador"
TAMANHO="$(du -sk --exclude=DEBIAN "$RAIZ" | cut -f1)"
sed -i "s/^Installed-Size:.*/Installed-Size: $TAMANHO/" "$RAIZ/DEBIAN/control"
(cd "$RAIZ" && find . -path ./DEBIAN -prune -o -type f -printf '%P\0' | sort -z | xargs -0 md5sum > DEBIAN/md5sums)
dpkg-deb --root-owner-group -Zxz -b "$RAIZ" "$DEB"
echo "navegador/ incluído em $DEB"
