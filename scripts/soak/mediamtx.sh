#!/usr/bin/env bash
# Sobe um servidor MediaMTX local para o soak transmitir de verdade (RTMP,
# SRT) e ler de volta (RTMP, RTSP). Baixa a versão oficial do GitHub para o
# sistema atual (Linux, macOS ou Windows/Git Bash), liga a API (porta 9997) e
# espera ela responder. O servidor fica rodando em segundo plano.
#
# Uso:   scripts/soak/mediamtx.sh [pasta] [versão]
# Depois: SINTONIA_SOAK_MEDIAMTX=127.0.0.1 cargo test -p sintonia-engine \
#           --release --test soak -- --ignored --nocapture
# Log do servidor: <pasta>/mediamtx.log · PID: <pasta>/mediamtx.pid
set -euo pipefail

PASTA="${1:-${RUNNER_TEMP:-/tmp}/mediamtx}"
VERSAO="${2:-${MEDIAMTX_VERSION:-1.21.4}}"
VERSAO="${VERSAO#v}"

case "$(uname -s)" in
  Linux) so=linux; ext=tar.gz; bin=mediamtx ;;
  Darwin) so=darwin; ext=tar.gz; bin=mediamtx ;;
  MINGW* | MSYS* | CYGWIN*) so=windows; ext=zip; bin=mediamtx.exe ;;
  *) echo "sistema não suportado: $(uname -s)"; exit 2 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arq=amd64 ;;
  arm64 | aarch64) arq=arm64 ;;
  *) echo "processador não suportado: $(uname -m)"; exit 2 ;;
esac

mkdir -p "$PASTA"
cd "$PASTA"
if [ ! -x "$bin" ]; then
  pacote="mediamtx_v${VERSAO}_${so}_${arq}.${ext}"
  url="https://github.com/bluenviron/mediamtx/releases/download/v${VERSAO}/${pacote}"
  echo "== baixando $url"
  curl -fsSL --retry 4 --retry-delay 3 -o "$pacote" "$url"
  if [ "$ext" = zip ]; then
    unzip -oq "$pacote" || 7z x -y "$pacote" > /dev/null
  else
    tar -xzf "$pacote"
  fi
  rm -f "$pacote"
fi

echo "== subindo o MediaMTX $VERSAO ($so/$arq)"
# API ligada (só para o próprio computador, pela configuração padrão); HLS e
# WebRTC desligados (o soak não usa).
MTX_API=yes MTX_HLS=no MTX_WEBRTC=no nohup "./$bin" mediamtx.yml > mediamtx.log 2>&1 &
echo $! > mediamtx.pid

for _ in $(seq 1 30); do
  if curl -fs http://127.0.0.1:9997/v3/paths/list > /dev/null 2>&1; then
    echo "MediaMTX no ar: RTMP 1935, RTSP 8554, SRT 8890, API 9997"
    exit 0
  fi
  if ! kill -0 "$(cat mediamtx.pid)" 2>/dev/null; then
    echo "o MediaMTX fechou ao abrir:"; tail -20 mediamtx.log; exit 1
  fi
  sleep 1
done
echo "a API do MediaMTX não respondeu em 30 s:"; tail -20 mediamtx.log
exit 1
