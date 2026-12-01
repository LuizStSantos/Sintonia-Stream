#!/bin/bash
# Monta "Sintonia Stream.app" a partir do executável (uso: criar-app.sh <executavel>).
# O app usa o GStreamer.framework instalado em /Library/Frameworks.
set -euo pipefail
BIN="$1"
RAIZ="$(cd "$(dirname "$0")/../.." && pwd)"
VERSAO="$(grep -m1 '^version' "$RAIZ/Cargo.toml" | cut -d'"' -f2)"
APP="Sintonia Stream.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/sintonia-stream"
chmod +x "$APP/Contents/MacOS/sintonia-stream"

# Ícone .icns a partir do ícone do Sintonia (1024 px), nos tamanhos exigidos pelo macOS.
ICONSET="$(mktemp -d)/sintonia.iconset"
mkdir -p "$ICONSET"
ORIGEM="$RAIZ/assets/icons/icone-1024.png"
for t in 16 32 128 256 512; do
  sips -z $t $t "$ORIGEM" --out "$ICONSET/icon_${t}x${t}.png" >/dev/null
  sips -z $((t*2)) $((t*2)) "$ORIGEM" --out "$ICONSET/icon_${t}x${t}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/sintonia.icns"

sed "s/__VERSAO__/$VERSAO/g" "$RAIZ/packaging/macos/Info.plist" > "$APP/Contents/Info.plist"
# Assinatura local ("ad-hoc"): basta para abrir com botão direito → Abrir.
codesign --force --deep --sign - "$APP" || true
echo "Criado: $APP ($VERSAO)"
