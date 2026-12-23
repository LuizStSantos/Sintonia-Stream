#!/usr/bin/env bash
# Soak da interface: abre o Sintonia Stream numa tela virtual (Xvfb) com
# entradas e fica operando pelo teclado (Preview, Quick Play, Cut, FTB, play) e
# pelo mouse (Composer: mover camada, desfazer e refazer, criar e tirar guia,
# seleção em área;
# Fontes de dados: escolher a linha pela lista, pela busca e na tabela;
# Configurações → Tela cheia e a abertura dela ao iniciar; janela da Saída
# Externa com duas saídas NDI e a saída SDI) e
# pela API de controle remoto (JSON, web e TCP do vMix, e um cliente WebSocket
# conectado o tempo todo) por N minutos. Reprova se o programa fechar sozinho,
# se aparecer um relatório de travamento ("travamento-*.txt") ou "panicked" no
# log, se a memória crescer demais ou se a API parar de responder.
#
# Uso:   scripts/soak/interface.sh [minutos] [pasta-de-saída]
# Exige: Xvfb, xdotool, ImageMagick (import), gst-launch-1.0, curl e python3.
# Com uma placa por Vulkan (no CI, a lavapipe do mesa-vulkan-drivers), abre
# também a janela na placa de vídeo antes do soak.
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
# API de controle remoto ligada pelo arquivo de configurações do soak.
API_PORTA="${SINTONIA_SOAK_API_PORTA:-18088}"
API_TCP="${SINTONIA_SOAK_API_TCP:-18099}"
API_SENHA="soak-da-api"

# Passos, em ciclo (teclas do Sintonia; "espera" = só deixa rodar;
# "clique x y", "duplo x y" e "arrasta x1 y1 x2 y2" = mouse, em pixels da
# janela 1600x900; "janela L A" = tamanho da janela; "type texto" = digitar).
# Composer: o botão fica em (1349,873); a tela do modelo "Terço inferior" vai
# de (421,254) a (1024,593), com a régua de cima em y=244; "Tocar animação" fica
# embaixo dela, em (478,619) (o Composer fecha no meio da animação: a prévia para).
# Depois de mover a camada e devolvê-la, Ctrl+Z desfaz a volta e o botão
# Refazer (884,172) a refaz (o modelo termina como começou). Engrenagem do título
# (entrada 4) em (963,722): na janela grande, aba Áudio em (337,290), Fechar em
# (1285,765).
# Fontes de dados: duplo clique no título (858,610) abre o Editor de título;
# nele, a lista da linha do campo {nome} fica em (620,416), a da prévia em
# (1040,594), a seta "próxima linha" em (1187,594) e Fechar em (1155,652).
# Menu Overlay (341,27) → Fontes de dados… (400,149): uma linha da tabela em
# (1150,666), a lista da linha em (880,513) e o X da janela em (1263,107).
# Tela cheia: a setinha (1332,25) abre o menu; "Onde" (1390,313) abre
# Configurações → Tela cheia, com os cartões "Numa janela" (807,265) e
# "Monitor 1" (807,323); Cancelar em (1114,800).
# Saída Externa: a engrenagem (377,853) abre a janela (lista à esquerda,
# ajustes à direita); o "+" do NDI (595,224) cria e escolhe a 2ª saída NDI, com
# Tamanho em (1020,462) → 640×360 (851,557) e "Mostra" em (1020,426) →
# "Entrada · camera" (875,521). A linha da SDI fica em (475,438): Ligada/Desligada
# em (1193,225), "Mostra" em (1020,609) → "Entrada · camera" (880,704).
# Cancelar em (1104,730).
# Configurações (253,27) → "Placa de vídeo" (403,471): lista as placas em
# segundo plano; o 2º cartão (1075,282) é a 1ª placa encontrada (no Xvfb, a
# llvmpipe) e "Testar a placa" (597,556) faz o Fade na placa e no processador
# (sem placa nenhuma o botão fica desligado e o clique não faz nada). Depois
# "Saídas e encoders" (403,510): onde cada saída codifica e o botão "Usar a placa
# de vídeo em tudo", que só aparece com encoder de hardware; Cancelar em
# (1114,800) descarta a escolha.
# Mixer de áudio (caixas de tamanho fixo): o fader do Master fica em x=1262, de
# y≈632 a y≈750 (botão em y≈665); arrastar baixa o volume e o duplo clique volta
# a 0 dB. O M da primeira caixa de canal fica em (1327,791): dois cliques
# silenciam e voltam o som.
# Divisória entre o Preview/Output e as entradas: o puxador fica em (790,526);
# arrastar até (790,400) encolhe os monitores e o duplo clique nele (agora em
# y=400) volta ao tamanho automático.
# Com a divisória em y=400 a coluna de transições esconde as Transições 3 e 4
# (ficam Fade e Wipe); mais baixa ainda, esconde todas e só então se aperta
# (Quick Play e Cut lado a lado, FTB junto dos overlays).
# Barra do player do Preview (vt no Preview com "key 1"): voltar ao início em
# (35,494), tocar/pausar em (69,494) e loop em (681,494), todos 28x24. O botão
# das Áreas seguras (com ▾) fica em (673,69): EBU/SMPTE em (769,154) liga a guia
# (o botão fica vermelho) e Desligada em (713,125) desliga; Esc fecha o menu.
# Tela estreita/em pé: "janela L A" muda o tamanho da janela. Com 720x900 a
# barra de cima compacta (marca só com o ícone, Tela cheia só ícone) e na de
# baixo só ficam "+", Gravar e "Mais" (em 274,853, com Transmitir, Externa,
# MultiCorder e PlayList); Esc fecha o menu e a janela volta a 1600x900.
# Janela mínima (1100x650): "Adicionar Entrada" fica em (90,603) e, na janela
# dela, a última aba (Gerador) em (200,494) — as abas encolhem para caber (antes
# o Gerador ficava cortado). Esc fecha a janela e a janela volta a 1600x900.
# Esc também fecha as janelas sem rascunho: as configurações da entrada 4
# (engrenagem em 963,722) e a PlayList (engrenagem em 975,853).
# X das janelas com rascunho: com mudança não salva aparece "Salvar as
# mudanças?" (Continuar editando em 739,493; Não salvar em 859,493; Esc =
# continuar). Configurações (253,27) → Geral (422,159), marca "Começar com o
# mixer minimizado" (555,294) e clica no X (1252,97): uma vez Esc + Cancelar
# (1114,800), outra "Não salvar". Automação (476,27) → Regras (540,62) → Nova
# regra (431,670) → X (1302,71) → Não salvar (a regra some). MultiCorder
# (engrenagem 801,853): marca "Novo arquivo a cada" (587,665), X (1152,141),
# Continuar editando e Cancelar (1014,762).
# Divisória do mixer de áudio: fica na borda esquerda dele (x=1161 com a largura
# padrão); arrastar até x=1000 alarga o mixer e o duplo clique (agora em x=998)
# volta à largura padrão.
# API: "api <JSON>" = POST /api/v1/comando; "web <caminho>" = GET com a senha
# (API própria ou web do vMix); "vmix <linha>" = TCP do vMix (Companion).
# Reprova se a API não responder (resposta de erro de comando não reprova).
PASSOS=(
  "key 1" "key space" "espera" "key 2" "key Return" "key 3" "key space"
  "key f" "espera" "key f" "key 1" "key p" "espera" "key p" "key 2"
  "key space" "key 3" "key Return"
  "clique 1349 873" "espera"
  "arrasta 590 515 690 415" "arrasta 690 415 590 515" "key ctrl+z" "clique 884 172"
  "arrasta 700 244 700 400" "arrasta 700 400 700 660"
  "arrasta 860 280 1000 350" "clique 478 619" "espera" "clique 1349 873"
  "clique 963 722" "espera" "clique 337 290" "espera" "clique 1285 765"
  "duplo 858 610" "espera" "clique 620 416" "type joao" "key Return"
  "clique 1187 594" "clique 1040 594" "type 7" "key Return" "clique 1155 652"
  "clique 341 27" "clique 400 149" "espera" "clique 1150 666" "clique 880 513"
  "type 22" "key Return" "clique 1263 107"
  "clique 1332 25" "clique 1390 313" "espera" "clique 807 323" "clique 807 265"
  "clique 1114 800"
  "clique 377 853" "espera" "clique 595 224" "clique 1020 462" "clique 851 557"
  "clique 1020 426" "clique 875 521" "clique 475 438" "clique 1193 225"
  "clique 1020 609" "clique 880 704" "clique 1104 730"
  "clique 253 27" "espera" "clique 403 471" "espera" "clique 1075 282"
  "clique 597 556" "espera" "espera" "clique 403 510" "espera" "clique 1114 800"
  "arrasta 1262 665 1262 700" "duplo 1262 700" "clique 1327 791" "clique 1327 791"
  "arrasta 790 526 790 400" "espera" "duplo 790 400"
  "key 1" "clique 35 494" "clique 69 494" "espera" "clique 69 494" "clique 681 494"
  "clique 681 494" "clique 673 69" "clique 769 154" "key Escape" "clique 673 69"
  "clique 713 125" "key Escape"
  "janela 720 900" "espera" "clique 274 853" "key Escape" "janela 1600 900" "espera"
  "janela 1100 650" "espera" "clique 90 603" "espera" "clique 200 494" "espera"
  "key Escape" "janela 1600 900" "espera"
  "clique 963 722" "espera" "key Escape" "clique 975 853" "espera" "key Escape"
  "clique 253 27" "espera" "clique 422 159" "clique 555 294" "clique 1252 97" "espera"
  "key Escape" "clique 1114 800" "clique 253 27" "espera" "clique 555 294"
  "clique 1252 97" "espera" "clique 859 493"
  "clique 476 27" "clique 540 62" "espera" "clique 431 670" "clique 1302 71" "espera"
  "clique 859 493"
  "clique 801 853" "espera" "clique 587 665" "clique 1152 141" "espera" "clique 739 493"
  "clique 1014 762"
  "arrasta 1161 700 1000 700" "espera" "duplo 998 700"
  'api {"comando":"preview_proxima"}' "vmix FUNCTION Cut" "web /api/v1/estado"
  "vmix TALLY" 'api {"comando":"overlay_alterna","camada":2,"entrada":3}'
  "web /api?Function=PreviewInputNext" "vmix XMLTEXT vmix/active"
  'api {"comando":"overlay_alterna","camada":2,"entrada":3}' "web /api"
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
[inputs.source.bindings.nome]
source = 1
column = "Nome"
[inputs.source.bindings.cargo]
source = 1
column = "Cargo"
EOF

# Fonte de dados colada (25 convidados) para os campos do título acima.
CONVIDADOS="Nome,Cargo,Cidade"
for n in "Ana Ribeiro" "Bruno Lima" "Carla Souza" "Diego Alves" "Elisa Prado" "Fábio Nunes" \
  "Gabriela Rocha" "Heitor Campos" "Isabela Torres" "João Victor" "Karen Dias" \
  "Lucas Mendes" "Marina Costa" "Nicolas Pires" "Olívia Martins" "Paulo Henrique" \
  "Queila Barros" "Rafael Teixeira" "Sofia Andrade" "Thiago Moreira" "Úrsula Lopes" \
  "Vinícius Freitas" "Wesley Ramos" "Ximena Duarte" "Yara Cardoso"; do
  CONVIDADOS="$CONVIDADOS
$n,Repórter,Rio"
done

cat > "$SAIDA/configuracoes.toml" <<EOF
[interface]
confirm_close = false
confirm_close_when_live = false

# Coluna central: a transição 4 escondida e dois relógios (hora redesenhada
# a cada segundo durante o soak inteiro).
[interface.center_column]
transitions = [true, true, true, false]

[[interface.center_column.clocks]]
name = "Brasília"
timezone = "America/Sao_Paulo"

[[interface.center_column.clocks]]
timezone = "Europe/Lisbon"
seconds = false

# Tela cheia "sozinha ao iniciar" no automático: no Xvfb só há um monitor,
# então ela não abre e aparece o aviso (o caminho da abertura roda inteiro).
[interface.fullscreen]
open_on_start = true

[audio.monitor]
enabled = false

[api]
enabled = true
port = $API_PORTA
password = "$API_SENHA"
vmix_tcp = true
tcp_port = $API_TCP

[[overlays.sources]]
id = 1
name = "Convidados"
refresh_secs = 0
[overlays.sources.kind]
tipo = "csv"
url = ""
header = "Sim"
text = """
$CONVIDADOS
"""
EOF

echo "== tela virtual $TELA"
Xvfb "$TELA" -screen 0 1600x900x24 -nolisten tcp > "$SAIDA/xvfb.log" 2>&1 &
XVFB=$!
export DISPLAY="$TELA" LIBGL_ALWAYS_SOFTWARE=1
APP=""
WS=""
limpar() {
  [ -n "$APP" ] && kill "$APP" 2>/dev/null || true
  [ -n "$WS" ] && kill "$WS" 2>/dev/null || true
  kill "$XVFB" 2>/dev/null || true
}
trap limpar EXIT
sleep 2

# Primeira vez neste computador (sem arquivo de configurações): a pergunta do
# formato do projeto aparece; Enter = Começar (Full HD 30p, já marcado) e as
# configurações ficam gravadas, sem reabrir.
echo "== primeira vez (pergunta do formato do projeto)"
PRIMEIRA="$SAIDA/primeira-vez.toml"
rm -f "$PRIMEIRA"
find "$SAIDA/dados" -name 'em-execucao.txt' -delete 2>/dev/null || true
"$BIN" --settings "$PRIMEIRA" > "$SAIDA/primeira-vez.log" 2>&1 &
PRIMEIRO=$!
JANELA=""
for _ in $(seq 1 60); do
  JANELA="$(xdotool search --name '^Sintonia Stream' 2>/dev/null | head -1 || true)"
  [ -n "$JANELA" ] && break
  sleep 1
done
[ -n "$JANELA" ] || { echo "primeira vez: a janela não apareceu em 60 s"; exit 1; }
xdotool windowsize "$JANELA" 1600 900 windowmove "$JANELA" 0 0 2>/dev/null || true
sleep 4
import -window root "$SAIDA/primeira-vez.png" 2>/dev/null || true
xdotool windowfocus "$JANELA" 2>/dev/null || true
xdotool key --window "$JANELA" Return 2>/dev/null || true
for _ in $(seq 1 20); do
  [ -f "$PRIMEIRA" ] && break
  sleep 0.5
done
kill "$PRIMEIRO" 2>/dev/null || true
wait "$PRIMEIRO" 2>/dev/null || true
find "$SAIDA/dados" -name 'em-execucao.txt' -delete 2>/dev/null || true
grep -A3 '^\[video\]' "$PRIMEIRA" 2>/dev/null | grep -q '^width = 1920' \
  || { echo "primeira vez: o formato do projeto não foi gravado"; tail -20 "$SAIDA/primeira-vez.log"; exit 1; }
echo "primeira vez: formato do projeto gravado (Full HD 30p)"

# Janela na placa de vídeo (fase 2 do ADR 0006): com a placa por Vulkan (no CI,
# a lavapipe, por software) escolhida pelo nome, a janela desenha nela e mostra
# o Preview e o Output direto das imagens do mixer. Sem placa com Vulkan, pula.
echo "== janela na placa de vídeo"
PLACA="$(sed 's/\x1b\[[0-9;]*m//g' "$SAIDA/primeira-vez.log" \
  | grep -o 'placas de vídeo ([0-9]* ms): .*' | head -1 \
  | sed 's/^placas de vídeo ([0-9]* ms): //' | tr ';' '\n' | grep '· Vulkan ·' | head -1 \
  | sed 's/ \[.*//; s/^ *//' || true)"
if [ -z "$PLACA" ]; then
  echo "janela na placa: ignorada (nenhuma placa com Vulkan; a janela fica no OpenGL)"
else
  cat > "$SAIDA/placa.toml" <<EOF2
[interface]
confirm_close = false
confirm_close_when_live = false

[audio.monitor]
enabled = false

[gpu]
mode = "chosen"
adapter = "$PLACA"
EOF2
  find "$SAIDA/dados" -name 'em-execucao.txt' -delete 2>/dev/null || true
  "$BIN" --settings "$SAIDA/placa.toml" -i "$SAIDA/midia/camera.mp4" -i "$SAIDA/midia/logo.png" \
    --program 1 --preview 2 > "$SAIDA/janela-na-placa.log" 2>&1 &
  NA_PLACA=$!
  JANELA=""
  for _ in $(seq 1 60); do
    JANELA="$(xdotool search --name '^Sintonia Stream' 2>/dev/null | head -1 || true)"
    [ -n "$JANELA" ] && break
    kill -0 "$NA_PLACA" 2>/dev/null || break
    sleep 1
  done
  [ -n "$JANELA" ] && xdotool windowsize "$JANELA" 1600 900 windowmove "$JANELA" 0 0 2>/dev/null || true
  sleep 8
  import -window root "$SAIDA/janela-na-placa.png" 2>/dev/null || true
  VIVO=1
  kill -0 "$NA_PLACA" 2>/dev/null || VIVO=0
  kill "$NA_PLACA" 2>/dev/null || true
  wait "$NA_PLACA" 2>/dev/null || true
  find "$SAIDA/dados" -name 'em-execucao.txt' -delete 2>/dev/null || true
  if [ "$VIVO" = 0 ] || [ -z "$JANELA" ] \
    || ! grep -q 'Preview e Output direto da placa de vídeo' "$SAIDA/janela-na-placa.log" \
    || grep -q 'panicked' "$SAIDA/janela-na-placa.log"; then
    echo "janela na placa ($PLACA): não mostrou o Preview e o Output direto da placa"
    tail -30 "$SAIDA/janela-na-placa.log"
    exit 1
  fi
  echo "janela na placa: $PLACA, Preview e Output direto da placa"
fi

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

# Cliente WebSocket conectado o soak inteiro (estado, níveis e um comando a cada 20 s).
python3 "$(dirname "$0")/ws_ouvinte.py" "$API_PORTA" "$API_SENHA" "$SAIDA/websocket.txt" \
  > "$SAIDA/websocket.log" 2>&1 &
WS=$!

API_PASSOS=0
API_FALHAS=0
API_ULTIMA_FALHA=""
# Um passo de API; só "sem resposta" conta como falha.
passo_api() {
  local tipo="$1" resto="$2" codigo resposta
  API_PASSOS=$(( API_PASSOS + 1 ))
  case "$tipo" in
    api)
      codigo="$(curl -s -m 5 -o /dev/null -w '%{http_code}' -H "X-Senha: $API_SENHA" \
        -H 'Content-Type: application/json' --data-raw "$resto" \
        "http://127.0.0.1:$API_PORTA/api/v1/comando" || true)" ;;
    web)
      codigo="$(curl -s -m 5 -o /dev/null -w '%{http_code}' -u "soak:$API_SENHA" \
        "http://127.0.0.1:$API_PORTA$resto" || true)" ;;
    vmix)
      resposta="$(exec 3<>"/dev/tcp/127.0.0.1/$API_TCP" 2>/dev/null || exit 0
        printf '%s\r\nQUIT\r\n' "$resto" >&3
        timeout 5 cat <&3 | sed -n 2p | tr -d '\r')"
      case "$resposta" in "${resto%% *} OK"* | "${resto%% *} ER"*) codigo=200 ;; *) codigo=000 ;; esac ;;
  esac
  case "${codigo:-000}" in
    000 | 5??) if [ "$tipo" != web ] || [ "${codigo:-000}" = 000 ]; then
        API_FALHAS=$(( API_FALHAS + 1 )); API_ULTIMA_FALHA="$tipo $resto → ${codigo:-sem resposta}"
      fi ;;
  esac
}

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
      api | web | vmix)
        passo_api "$tipo" "${acao#* }" ;;
      clique)
        xdotool mousemove --window "$JANELA" "$x" "$y" sleep 0.2 click 1 2>/dev/null || true ;;
      duplo)
        xdotool mousemove --window "$JANELA" "$x" "$y" sleep 0.2 \
          click --repeat 2 --delay 80 1 2>/dev/null || true ;;
      janela)
        xdotool windowsize "$JANELA" "$x" "$y" 2>/dev/null || true ;;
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
# WebSocket: ainda conectado, recebendo estado e níveis, comandos respondidos.
WS_RESUMO="$(cat "$SAIDA/websocket.txt" 2>/dev/null || echo "0 0 0 0 0")"
read -r ws_estados ws_niveis ws_ok ws_erros ws_ultima <<< "$WS_RESUMO"
if [ -z "$FALHA" ]; then
  if ! kill -0 "$WS" 2>/dev/null; then
    FALHA="o cliente WebSocket caiu: $(tail -1 "$SAIDA/websocket.log" 2>/dev/null)"
  elif [ "$ws_estados" -lt 1 ] || [ "$ws_niveis" -lt 10 ] || [ $(( $(date +%s) - ws_ultima )) -gt 15 ]; then
    FALHA="o WebSocket parou de receber (estados $ws_estados, níveis $ws_niveis)"
  elif [ "$MINUTOS" -ge 1 ] && [ "$ws_ok" -lt 1 ]; then
    FALHA="o WebSocket não respondeu aos comandos (ok $ws_ok, erro $ws_erros)"
  fi
fi
kill "$WS" 2>/dev/null || true
WS=""
if [ -z "$FALHA" ] && [ "$API_FALHAS" -gt 2 ]; then
  FALHA="a API não respondeu $API_FALHAS de $API_PASSOS vezes (última: $API_ULTIMA_FALHA)"
fi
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
  echo "$MINUTOS min no Xvfb, $PASSO passos de teclado, mouse e API (Preview, Quick Play, Cut, FTB, play, Composer desfazendo e tocando a animação, fontes de dados, Tela cheia, Saída Externa, fader e mudo do mixer, Placa de vídeo com teste, Saídas e encoders, botões do player e Áreas seguras, divisória dos monitores, tela estreita, janela mínima com Adicionar Entrada, Esc nas janelas, \"Salvar as mudanças?\" no X das janelas, divisória do mixer, primeira vez, janela na placa de vídeo, controle remoto)."
  echo "API: $API_PASSOS passos (HTTP e TCP do vMix), $API_FALHAS sem resposta; WebSocket: $ws_estados estados, $ws_niveis níveis, $ws_ok comandos ok."
  echo "Memória: ${MEM_BASE:-?} MB após 1 min → ${MEM_FINAL:-?} MB no fim."
  [ -n "$FALHA" ] && { echo; echo "**Problema:** $FALHA"; }
  echo
  echo "Telas, log do programa e memoria.csv estão no artefato."
} > "$SAIDA/relatorio.md"
cat "$SAIDA/relatorio.md"
[ -z "$FALHA" ]
