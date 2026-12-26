#!/usr/bin/env bash
# Prints do README (docs/imagens/*.png), sempre do mesmo jeito: mídias
# desenhadas por scripts/prints/midia.py (nada de terceiros), um preset com
# câmeras, VT, título, logo e áudios, o programa numa tela virtual (Xvfb) e a
# API para montar a cena. Nenhuma chave nem endereço de transmissão aparece.
#
# Uso:
#   ./scripts/prints/readme.sh                 # compila em release e grava em docs/imagens
#   ./scripts/prints/readme.sh /tmp/prints     # grava em outra pasta
#   SINTONIA_BIN=target/debug/sintonia-stream ./scripts/prints/readme.sh
#
# Exige: Xvfb, xdotool, ImageMagick (import), gst-launch-1.0 (x264enc,
# avenc_aac), curl e python3 com Pillow. Cuida dele o agente readme-sintonia.
set -euo pipefail

RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
DESTINO="$(mkdir -p "${1:-$RAIZ/docs/imagens}" && cd "${1:-$RAIZ/docs/imagens}" && pwd)"
TELA="${SINTONIA_PRINTS_TELA:-:97}"
TRAB="$(mktemp -d)"
PORTA=18788
SENHA="prints-$$"
LARGURA=1600
ALTURA=900

if [ -n "${SINTONIA_BIN:-}" ]; then
  BIN="$SINTONIA_BIN"
else
  (cd "$RAIZ" && cargo build --release -q -p sintonia-stream)
  BIN="$RAIZ/target/release/sintonia-stream"
fi

XVFB=""
APP=""
encerrar() {
  [ -n "$APP" ] && kill "$APP" 2>/dev/null || true
  [ -n "$XVFB" ] && kill "$XVFB" 2>/dev/null || true
  # SINTONIA_PRINTS_MANTER=1 guarda a pasta de trabalho (logs, preset) para ver um erro.
  if [ -n "${SINTONIA_PRINTS_MANTER:-}" ]; then echo "pasta de trabalho: $TRAB"; else rm -rf "$TRAB"; fi
}
trap encerrar EXIT

echo "== mídias de exemplo"
M="$TRAB/midia"
python3 "$RAIZ/scripts/prints/midia.py" "$M"
# Câmera 1: o estúdio animado com som (ruído rosa, como um ambiente).
gst-launch-1.0 -q -e \
  multifilesrc location="$M/quadros/q%04d.png" index=0 stop-index=239 \
    caps="image/png,framerate=30/1" ! pngdec ! videoconvert ! video/x-raw,format=I420 \
  ! x264enc speed-preset=fast ! h264parse ! mp4mux name=mux ! filesink location="$M/camera-1.mp4" \
  audiotestsrc wave=pink-noise volume=0.35 samplesperbuffer=1600 num-buffers=240 \
  ! audio/x-raw,rate=48000,channels=2 ! audioconvert ! avenc_aac ! aacparse ! mux.
rm -rf "$M/quadros"
gst-launch-1.0 -q audiotestsrc wave=pink-noise volume=0.25 samplesperbuffer=1600 num-buffers=600 \
  ! audio/x-raw,rate=48000,channels=1 ! wavenc ! filesink location="$M/microfone.wav"
gst-launch-1.0 -q audiomixer name=mix ! audio/x-raw,rate=48000,channels=2 ! wavenc \
  ! filesink location="$M/trilha.wav" \
  audiotestsrc freq=220 volume=0.12 samplesperbuffer=1600 num-buffers=600 ! mix. \
  audiotestsrc freq=277.2 volume=0.09 samplesperbuffer=1600 num-buffers=600 ! mix. \
  audiotestsrc freq=329.6 volume=0.09 samplesperbuffer=1600 num-buffers=600 ! mix.

# O nome do preset aparece no alto da janela.
PRESET="$TRAB/Programa da tarde.sintonia"
cat > "$PRESET" <<EOF
version = 1

[[inputs]]
title = "Câmera 1 · Estúdio"
looping = true
volume = 1.0
categoria = 5
[inputs.source]
tipo = "arquivo"
path = "$M/camera-1.mp4"

[[inputs]]
title = "Câmera 2 · Palco"
volume = 1.0
categoria = 2
[inputs.source]
tipo = "arquivo"
path = "$M/camera-2.png"

[[inputs]]
title = "Câmera 3 · Campo"
volume = 1.0
categoria = 1
[inputs.source]
tipo = "arquivo"
path = "$M/camera-3.png"

[[inputs]]
title = "VT Abertura"
volume = 1.0
categoria = 3
[inputs.source]
tipo = "arquivo"
path = "$M/abertura.png"

[[inputs]]
title = "Terço inferior"
volume = 1.0
categoria = 0
[inputs.source]
tipo = "titulo"
model = 1
[inputs.source.texts]
nome = "Ana Ribeiro"
cargo = "Repórter · São Paulo"

[[inputs]]
title = "Logo"
volume = 1.0
categoria = 0
[inputs.source]
tipo = "arquivo"
path = "$M/logo.png"

[[inputs]]
title = "Microfone 1"
looping = true
volume = 1.0
collapsed = true
categoria = 4
[inputs.source]
tipo = "arquivo"
path = "$M/microfone.wav"

[[inputs]]
title = "Trilha"
looping = true
volume = 0.7
collapsed = true
categoria = 4
[inputs.source]
tipo = "arquivo"
path = "$M/trilha.wav"
EOF

# Configurações de cada rodada: $1 = true para o tema claro; o resto vai junto.
configuracoes() {
  cat <<EOF
[video]
width = 1920
height = 1080
fps_num = 30
fps_den = 1

[interface]
light_theme = $1
confirm_close = false
confirm_close_when_live = false

[[interface.center_column.clocks]]
name = "Brasília"
timezone = "America/Sao_Paulo"

[audio.monitor]
enabled = false

[api]
enabled = true
port = $PORTA
password = "$SENHA"

[recording]
directory = "$TRAB/gravacoes"
# O aviso de pouco disco é do computador que tira os prints, não do programa.
warn_low_disk = false
EOF
  shift
  printf '%s\n' "$@"
}

echo "== tela virtual $TELA"
Xvfb "$TELA" -screen 0 "${LARGURA}x${ALTURA}x24" -nolisten tcp >/dev/null 2>&1 &
XVFB=$!
export DISPLAY="$TELA"
export XDG_DATA_HOME="$TRAB/dados" XDG_CONFIG_HOME="$TRAB/dados"
mkdir -p "$TRAB/gravacoes"
for _ in $(seq 1 50); do
  xdotool getdisplaygeometry >/dev/null 2>&1 && break
  sleep 0.2
done
xdotool getdisplaygeometry >/dev/null 2>&1 || { echo "a tela virtual $TELA não abriu"; exit 1; }
xdotool mousemove 1090 790

api() {
  curl -s -m 5 -o /dev/null -u "prints:$SENHA" "http://127.0.0.1:$PORTA/api?Function=$1" || true
}

janela() {
  xdotool search --name '^Sintonia Stream' 2>/dev/null | head -1 || true
}

# Abre o programa com as configurações dadas e espera a janela e a API.
abrir() {
  local nome="$1"
  shift
  configuracoes "$@" > "$TRAB/$nome.toml"
  find "$TRAB/dados" -name 'em-execucao.txt' -delete 2>/dev/null || true
  "$BIN" --settings "$TRAB/$nome.toml" --preset "$PRESET" \
    > "$TRAB/$nome.log" 2>&1 &
  APP=$!
  local w=""
  for _ in $(seq 1 60); do
    w="$(janela)"
    [ -n "$w" ] && curl -s -m 2 -o /dev/null -u "prints:$SENHA" "http://127.0.0.1:$PORTA/api" && break
    kill -0 "$APP" 2>/dev/null || { tail -20 "$TRAB/$nome.log"; exit 1; }
    sleep 1
  done
  [ -n "$w" ] || { echo "a janela não abriu"; tail -20 "$TRAB/$nome.log"; exit 1; }
  xdotool windowsize "$w" "$LARGURA" "$ALTURA" windowmove "$w" 0 0
  # As entradas do preset abrem em segundo plano.
  sleep 8
}

# A cena de sempre: Câmera 2 no Preview, Câmera 1 no Output com o título e a
# logo por cima, gravando.
cena() {
  api "PreviewInput&Input=2"
  api "ActiveInput&Input=1"
  api "OverlayInput1In&Input=5"
  api "OverlayInput2In&Input=6"
  api "Play&Input=7"
  api "Play&Input=8"
  api "StartRecording"
  sleep 4
}

fechar() {
  api "StopRecording"
  sleep 1
  kill "$APP" 2>/dev/null || true
  wait "$APP" 2>/dev/null || true
  APP=""
  sleep 1
}

print() {
  import -window root "$TRAB/$1.png"
  python3 - "$TRAB/$1.png" "$DESTINO/$1.png" <<'PY'
import sys
from PIL import Image
Image.open(sys.argv[1]).convert("RGB").save(sys.argv[2], optimize=True)
PY
  echo "print: $DESTINO/$1.png"
}

# O mouse fica numa área vazia das entradas (sem dica aberta) e a tela redesenha.
mouse_parado() {
  xdotool mousemove 1090 790
  sleep 1.5
}

clicar() {
  xdotool mousemove --window "$(janela)" "$1" "$2" sleep 0.3 click 1
  sleep "${3:-2}"
}

echo "== tema escuro"
abrir escuro false
cena
mouse_parado
print tela-principal
# Composer (botão na barra de baixo, à direita), com a camada "Nome"
# escolhida para mostrar as propriedades; fecha no X.
clicar 1350 853 4
clicar 1090 265 2
print composer
clicar 1403 117 2
# Adicionar Entrada → Título: os modelos prontos (sem câmera aqui para listar).
clicar 100 853 3
clicar 444 506 3
print adicionar-entrada
clicar 1203 197 2
fechar

echo "== tema claro"
abrir claro true
cena
mouse_parado
print tela-tema-claro
fechar

echo "== saída vertical"
abrir vertical false '' '[vertical]' 'enabled = true' 'model = "fundo_desfocado"' 'monitor = true'
cena
mouse_parado
print tela-vertical
fechar

echo "pronto: prints em $DESTINO"
