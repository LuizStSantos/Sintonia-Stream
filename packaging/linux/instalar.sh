#!/usr/bin/env bash
# Instala o Sintonia Stream para o usuário atual (sem sudo):
# executável em ~/.local/bin, atalho no menu, ícone e o navegador embutido
# em ~/.local/lib/sintonia-stream/navegador.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 sintonia-stream ~/.local/bin/sintonia-stream
install -m 644 sintonia-stream.png ~/.local/share/icons/hicolor/256x256/apps/sintonia-stream.png
install -m 644 sintonia-stream.desktop ~/.local/share/applications/sintonia-stream.desktop
# Navegador embutido (entrada Navegador): o auxiliar e o Chromium dele.
if [ -d navegador ]; then
  rm -rf ~/.local/lib/sintonia-stream/navegador
  mkdir -p ~/.local/lib/sintonia-stream
  cp -R navegador ~/.local/lib/sintonia-stream/
  chmod 755 ~/.local/lib/sintonia-stream/navegador/sintonia-navegador
fi
command -v update-desktop-database >/dev/null && update-desktop-database ~/.local/share/applications || true
echo "Sintonia Stream instalado. Procure por \"Sintonia Stream\" no menu de aplicativos."
if ! command -v gst-inspect-1.0 >/dev/null; then
  echo
  echo "Atenção: o GStreamer não foi encontrado. No Ubuntu/Debian instale com:"
  echo "  sudo apt install gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-libav gstreamer1.0-x"
fi
