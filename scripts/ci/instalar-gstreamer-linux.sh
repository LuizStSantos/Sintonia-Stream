#!/usr/bin/env bash
# Instala o GStreamer (bibliotecas de desenvolvimento + plugins) e as
# dependências da interface no Ubuntu/Debian. Usado pelo CI e por quem
# desenvolve no Linux. O Mesa (lavapipe/llvmpipe) dá uma placa de vídeo por
# software para o teste do sintonia-gpu rodar mesmo sem placa.
set -euo pipefail
SUDO=""
if [ "$(id -u)" -ne 0 ]; then SUDO="sudo"; fi
$SUDO apt-get update
# Imagem ubuntu-22.04 do GitHub: o libunwind-14-dev (do LLVM) já instalado
# conflita com o libunwind-dev que o libgstreamer1.0-dev pede ("unmet
# dependencies ... libunwind-dev"). No CI, sai o do LLVM; fora dele, só avisa.
if dpkg -s libunwind-14-dev >/dev/null 2>&1; then
  if [ "${CI:-}" = "true" ]; then
    $SUDO env DEBIAN_FRONTEND=noninteractive apt-get remove -y libunwind-14-dev
  else
    echo "Aviso: libunwind-14-dev instalado; se o apt reclamar de libunwind-dev," >&2
    echo "remova-o (sudo apt-get remove libunwind-14-dev) e rode de novo." >&2
  fi
fi
$SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
  pkg-config \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad \
  gstreamer1.0-plugins-ugly gstreamer1.0-libav gstreamer1.0-tools gstreamer1.0-x \
  libxkbcommon-dev libwayland-dev libgl1-mesa-dev libx11-dev libxcursor-dev \
  libxrandr-dev libxi-dev libgtk-3-dev \
  mesa-vulkan-drivers libegl-mesa0 libgl1-mesa-dri
gst-inspect-1.0 --version
