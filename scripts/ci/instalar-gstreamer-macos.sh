#!/usr/bin/env bash
# Instala o GStreamer oficial (runtime + devel, binário universal) no macOS.
# Uso: instalar-gstreamer-macos.sh <versão>   (ex.: 1.28.9)
#
# No GitHub Actions também exporta PATH/PKG_CONFIG_PATH para os próximos passos.
set -euo pipefail
VERSAO="${1:?informe a versão do GStreamer, ex.: 1.28.9}"
BASE="https://gstreamer.freedesktop.org/data/pkg/osx/$VERSAO"
# GST_CACHE_DIR (opcional) guarda os pacotes entre execuções do CI.
PASTA="${GST_CACHE_DIR:-$(mktemp -d)}"
mkdir -p "$PASTA"
for pkg in "gstreamer-1.0-$VERSAO-universal.pkg" "gstreamer-1.0-devel-$VERSAO-universal.pkg"; do
  if [ ! -s "$PASTA/$pkg" ]; then
    echo "Baixando $pkg"
    curl -fsSL --retry 4 --retry-delay 5 -o "$PASTA/$pkg" "$BASE/$pkg"
  fi
  sudo installer -pkg "$PASTA/$pkg" -target /
done
FW="/Library/Frameworks/GStreamer.framework/Versions/1.0"
export PATH="$FW/bin:$PATH"
export PKG_CONFIG_PATH="$FW/lib/pkgconfig"
if [ -n "${GITHUB_PATH:-}" ]; then
  echo "$FW/bin" >> "$GITHUB_PATH"
  echo "PKG_CONFIG_PATH=$FW/lib/pkgconfig" >> "$GITHUB_ENV"
fi
pkg-config --modversion gstreamer-1.0
# Encoders H.264 presentes (os testes de gravação usam o primeiro de software).
for f in x264enc openh264enc vtenc_h264_hw vtenc_h264; do
  if gst-inspect-1.0 --exists "$f"; then echo "encoder: $f"; fi
done
