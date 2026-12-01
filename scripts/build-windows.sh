#!/usr/bin/env bash
# Gera o Sintonia Stream PORTÁTIL para Windows a partir do Linux (compilação
# cruzada MinGW) e empacota em .zip com o GStreamer embutido.
#
# Requisitos (Debian/Ubuntu):
#   sudo apt install gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 msitools
#   rustup target add x86_64-pc-windows-gnu
#
# Uso: ./scripts/build-windows.sh [pasta-do-gstreamer-mingw]
#   A pasta padrão é ~/.cache/sintonia/gstreamer-mingw; se não existir, o
#   GStreamer MinGW oficial (runtime + devel) é baixado e extraído nela.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSAO="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
GST_VERSAO="${GST_MINGW_VERSION:-1.26.11}"
GST="${1:-$HOME/.cache/sintonia/gstreamer-mingw}"
ALVO="x86_64-pc-windows-gnu"

# 1. GStreamer MinGW (os .msi oficiais extraem no Linux com msiextract).
RAIZ="$(find "$GST" -maxdepth 6 -type d -name 'mingw_x86_64' 2>/dev/null | head -1 || true)"
if [ -z "$RAIZ" ]; then
  mkdir -p "$GST/msi"
  for f in "gstreamer-1.0-mingw-x86_64-$GST_VERSAO.msi" "gstreamer-1.0-devel-mingw-x86_64-$GST_VERSAO.msi"; do
    [ -s "$GST/msi/$f" ] || curl -fL --retry 4 -o "$GST/msi/$f" \
      "https://gstreamer.freedesktop.org/data/pkg/windows/$GST_VERSAO/mingw/$f"
    msiextract -C "$GST" "$GST/msi/$f" >/dev/null
  done
  RAIZ="$(find "$GST" -maxdepth 6 -type d -name 'mingw_x86_64' | head -1)"
fi
echo "GStreamer MinGW em: $RAIZ"

# 2. pkg-config apontando para o GStreamer do Windows.
#    O pacote MinGW oficial traz o runtime do próprio compilador (libgcc.a,
#    libmingwex.a...). Se o linker enxergar essas bibliotecas, elas substituem
#    as do MinGW do sistema e o link falha (round/roundf indefinidos). Por isso
#    o linker recebe uma pasta só com as bibliotecas de importação do GStreamer.
PC="$(mktemp -d)"
LIBS="$PC/lib"
mkdir -p "$LIBS"
for f in "$RAIZ"/lib/*.a; do
  case "$(basename "$f")" in
    libgcc*.a | libmingw*.a | libmoldname.a | libstdc++*.a | libssp*.a | libwinpthread*.a | libpthread*.a | libm.a) ;;
    *) ln -sf "$f" "$LIBS/" ;;
  esac
done
for f in "$RAIZ"/lib/pkgconfig/*.pc; do
  sed -E -e "s|^prefix=.*|prefix=$RAIZ|" -e "s|^libdir=.*|libdir=$LIBS|" "$f" > "$PC/$(basename "$f")"
done
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_PATH="$PC"
export PKG_CONFIG_LIBDIR="$PC"

# 3. Compilação.
cargo build --release --locked -p sintonia-stream --target "$ALVO"

# 4. Pacote portátil: exe + só os plugins usados + as DLLs de que dependem.
PASTA="dist/Sintonia Stream"
rm -rf "$PASTA" && mkdir -p "$PASTA"
cp "target/$ALVO/release/sintonia-stream.exe" "$PASTA/Sintonia Stream.exe"
python3 scripts/package/gstreamer_portatil.py "$RAIZ" "$PASTA" "$PASTA/Sintonia Stream.exe"
# Os DLLs do pacote MinGW vêm com símbolos de depuração: remove para encolher.
if command -v x86_64-w64-mingw32-strip >/dev/null; then
  find "$PASTA" -name '*.dll' -exec x86_64-w64-mingw32-strip --strip-unneeded {} +
fi
cp packaging/windows/LEIA-ME.txt "$PASTA/"
ZIP="dist/sintonia-stream-$VERSAO-windows-x64.zip"
rm -f "$ZIP"
(cd dist && python3 -c "
import os, sys, zipfile
with zipfile.ZipFile(sys.argv[1], 'w', zipfile.ZIP_DEFLATED, compresslevel=6) as z:
    for raiz, _, arquivos in os.walk('Sintonia Stream'):
        for a in arquivos:
            z.write(os.path.join(raiz, a))
" "$(basename "$ZIP")")
echo "Pronto: $ZIP ($(du -h "$ZIP" | cut -f1))"
