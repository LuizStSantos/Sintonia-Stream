#!/usr/bin/env bash
# Soak da interface: abre o Sintonia Stream numa tela virtual (Xvfb) com
# entradas e fica operando pelo teclado (Preview, Quick Play, Cut, FTB, play) e
# pelo mouse (Composer: mover camada, criar e tirar guia, seleção em área)
# por N minutos. Reprova se o programa fechar sozinho, se aparecer um
# relatório de travamento ("travamento-*.txt") ou "panicked" no log, ou se a
# memória crescer demais.
#
# Uso:   scripts/soak/interface.sh [minutos] [pasta-de-saída]
# Exige: Xvfb, xdotool, ImageMagick (import) e gst-launch-1.0 (Linux).
# Binário: target/release/sintonia-stream (ou SINTONIA_BIN).
# Memória: SINTONIA_SOAK_MAX_MEMORIA_MB (padrão 500) de crescimento aceito.
#
# REGRA: recurso novo só de tela (sem nada na engine) → acrescente um passo em
# PASSOS abaixo; o resto entra no soak da engine (crates/sintonia-engine/tests/soak.rs).
set -euo pipefail

MINUTOS="${1:-5}"
SAIDA="${2:-soak-interface}"
BIN="${SINTONIA_BIN:-target/release/sintonia-stream}"
MAX_MEMORIA_MB="${SINTONIA_SOAK_MAX_MEMORIA_MB:-500}"
TELA="${SINTONIA_SOAK_TELA:-:97}"

# Passos, em ciclo (teclas do Sintonia; "espera" = só deixa rodar;
# "clique x y" e "arrasta x1 y1 x2 y2" = mouse, em pixels da janela 1600x900).
# Composer: o botão fica em (1349,873); a tela do modelo "Terço inferior" vai
# de (421,254) a (1024,593), com a régua de cima em y=244. Engrenagem do título
# (entrada 4) em (963,722): na janela grande, aba Áudio em (337,290), Fechar em
# (1285,765).
PASSOS=(
  "key 1" "key space" "espera" "key 2" "key Return" "key 3" "key space"
  "key f" "espera" "key f" "key 1" "key p" "espera" "key p" "key 2"
  "key space" "key 3" "key Return"
  "clique 1349 873" "espera"
  "arrasta 590 515 690 415" "arrasta 690 415 590 515"
  "arrasta 700 244 700 400" "arrasta 700 400 700 660"
  "arrasta 860 280 1000 350" "clique 1349 873"
  "clique 963 722" "espera" "clique 337 290" "espera" "clique 1285 765"
)

[ -x "$BIN" ] || { echo "binário não encontrado: $BIN (rode cargo build --release)"; exit 2; }
rm -rf "$SAIDA"
mkdir -p "$SAIDA/midia" "$SAIDA/dados"
SAIDA="$(cd "$SAIDA" && pwd)"
# Logs, configurações e "em execução" ficam dentro da pasta de saída.
export XDG_DATA_HOME="$SAIDA/dados" XDG_CONFIG_HOME="$SAIDA/dados"
LOGS="$XDG_DATA_HOME/sintoniastream/logs"

echo "== mídias de teste"
gst-launch-1.0 -q -e videotestsrc num-buffers=450 pattern=smpte \
  ! video/x-raw,width=640,height=360,framerate=30/1 ! x264enc speed-preset=ultrafast \
  ! h264parse ! mp4mux name=m ! filesink location="$SAIDA/midia/vt.mp4" \
  audiotestsrc num-buffers=650 ! audioconvert ! avenc_aac ! aacparse ! m.
gst-launch-1.0 -q -e videotestsrc num-buffers=300 pattern=ball \
  ! video/x-raw,width=640,height=360,framerate=30/1 ! x264enc speed-preset=ultrafast \
  ! h264parse ! mp4mux ! filesink location="$SAIDA/midia/camera.mp4"
gst-launch-1.0 -q videotestsrc num-buffers=1 pattern=snow \
  ! video/x-raw,width=400,height=400 ! pngenc ! filesink location="$SAIDA/midia/logo.png"

# As 3 mídias e um título (modelo "Terço inferior" do Composer), pelo preset.
cat > "$SAIDA/entradas.sintonia" <<EOF
version = 1

[[inputs]]
title = "vt"
volume = 1.0
[inputs.source]
tipo = "arquivo"
path = "$SAIDA/midia/vt.mp4"

[[inputs]]
title = "camera"
volume = 1.0
[inputs.source]
tipo = "arquivo"
path = "$SAIDA/midia/camera.mp4"

[[inputs]]
title = "logo"
volume = 1.0
[inputs.source]
tipo = "arquivo"
path = "$SAIDA/midia/logo.png"

[[inputs]]
title = "Terço inferior"
volume = 1.0
[inputs.source]
tipo = "titulo"
model = 1
[inputs.source.texts]
nome = "Soak da interface"
cargo = "Sintonia Stream"
EOF

cat > "$SAIDA/configuracoes.toml" <<'EOF'
[interface]
confirm_close = false
confirm_close_when_live = false

[audio.monitor]
enabled = false
EOF

echo "== tela virtual $TELA"
Xvfb "$TELA" -screen 0 1600x900x24 -nolisten tcp > "$SAIDA/xvfb.log" 2>&1 &
XVFB=$!
export DISPLAY="$TELA" LIBGL_ALWAYS_SOFTWARE=1
APP=""
limpar() {
  [ -n "$APP" ] && kill "$APP" 2>/dev/null || true
  kill "$XVFB" 2>/dev/null || true
}
trap limpar EXIT
sleep 2

echo "== abrindo o Sintonia Stream"
"$BIN" --settings "$SAIDA/configuracoes.toml" --preset "$SAIDA/entradas.sintonia" \
  > "$SAIDA/programa.log" 2>&1 &
APP=$!

JANELA=""
for _ in $(seq 1 60); do
  JANELA="$(xdotool search --name '^Sintonia Stream' 2>/dev/null | head -1 || true)"
  [ -n "$JANELA" ] && break
  kill -0 "$APP" 2>/dev/null || { echo "o programa fechou ao abrir"; tail -40 "$SAIDA/programa.log"; exit 1; }
  sleep 1
done
[ -n "$JANELA" ] || { echo "a janela não apareceu em 60 s"; exit 1; }
xdotool windowsize "$JANELA" 1600 900 windowmove "$JANELA" 0 0 2>/dev/null || true
sleep 3

memoria_mb() { echo $(( $(ps -o rss= -p "$APP" | tr -d ' ') / 1024 )); }

echo "minuto,memoria_mb" > "$SAIDA/memoria.csv"
FIM=$(( $(date +%s) + MINUTOS * 60 ))
INICIO=$(date +%s)
PASSO=0
PROXIMA_AMOSTRA=0
PROXIMA_TELA=0
MEM_BASE=""
FALHA=""
while [ "$(date +%s)" -lt "$FIM" ]; do
  if ! kill -0 "$APP" 2>/dev/null; then
    FALHA="o programa fechou sozinho depois de $(( ($(date +%s) - INICIO) / 60 )) min"
    break
  fi
  acao="${PASSOS[$(( PASSO % ${#PASSOS[@]} ))]}"
  PASSO=$(( PASSO + 1 ))
  if [ "$acao" != "espera" ]; then
    xdotool windowfocus "$JANELA" 2>/dev/null || true
    read -r tipo x y x2 y2 <<< "$acao"
    case "$tipo" in
      clique)
        xdotool mousemove --window "$JANELA" "$x" "$y" sleep 0.2 click 1 2>/dev/null || true ;;
      arrasta)
        xdotool mousemove --window "$JANELA" "$x" "$y" sleep 0.2 mousedown 1 sleep 0.2 \
          mousemove --window "$JANELA" $(( (x + x2) / 2 )) $(( (y + y2) / 2 )) sleep 0.2 \
          mousemove --window "$JANELA" "$x2" "$y2" sleep 0.2 mouseup 1 2>/dev/null || true ;;
      *)
        # shellcheck disable=SC2086
        xdotool $acao 2>/dev/null || true ;;
    esac
  fi
  agora=$(date +%s)
  if [ "$agora" -ge "$PROXIMA_AMOSTRA" ]; then
    mb="$(memoria_mb)"
    minuto=$(( (agora - INICIO) / 60 ))
    echo "$minuto,$mb" >> "$SAIDA/memoria.csv"
    # Base depois do 1º minuto (caches e pipelines já aquecidos).
    if [ -z "$MEM_BASE" ] && [ "$minuto" -ge 1 ]; then MEM_BASE="$mb"; fi
    PROXIMA_AMOSTRA=$(( agora + 30 ))
  fi
  if [ "$agora" -ge "$PROXIMA_TELA" ]; then
    import -window root "$SAIDA/tela-$(printf '%03d' $(( (agora - INICIO) / 60 ))).png" 2>/dev/null || true
    PROXIMA_TELA=$(( agora + 300 ))
  fi
  sleep 2
done

MEM_FINAL="$(kill -0 "$APP" 2>/dev/null && memoria_mb || echo "")"
import -window root "$SAIDA/tela-final.png" 2>/dev/null || true
if [ -z "$FALHA" ] && [ -n "$MEM_BASE" ] && [ -n "$MEM_FINAL" ] \
  && [ $(( MEM_FINAL - MEM_BASE )) -gt "$MAX_MEMORIA_MB" ]; then
  FALHA="memória cresceu $(( MEM_FINAL - MEM_BASE )) MB (de $MEM_BASE para $MEM_FINAL; limite $MAX_MEMORIA_MB)"
fi
kill "$APP" 2>/dev/null || true
wait "$APP" 2>/dev/null || true
APP=""

if ls "$LOGS"/travamento-*.txt > /dev/null 2>&1; then
  FALHA="${FALHA:+$FALHA; }relatório de travamento: $(basename "$(ls "$LOGS"/travamento-*.txt | head -1)")"
fi
if grep -q "panicked" "$SAIDA/programa.log"; then
  FALHA="${FALHA:+$FALHA; }\"panicked\" no log do programa"
fi
cp -r "$LOGS" "$SAIDA/logs" 2>/dev/null || true

{
  if [ -z "$FALHA" ]; then echo "## Soak da interface — aprovado"; else echo "## Soak da interface — REPROVADO"; fi
  echo
  echo "$MINUTOS min no Xvfb, $PASSO passos de teclado e mouse (Preview, Quick Play, Cut, FTB, play, Composer)."
  echo "Memória: ${MEM_BASE:-?} MB após 1 min → ${MEM_FINAL:-?} MB no fim."
  [ -n "$FALHA" ] && { echo; echo "**Problema:** $FALHA"; }
  echo
  echo "Telas, log do programa e memoria.csv estão no artefato."
} > "$SAIDA/relatorio.md"
cat "$SAIDA/relatorio.md"
[ -z "$FALHA" ]
