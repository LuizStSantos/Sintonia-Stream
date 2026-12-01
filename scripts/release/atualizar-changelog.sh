#!/usr/bin/env bash
# Gera a seção da versão no CHANGELOG.md a partir dos commits desde a última
# tag (Conventional Commits, via git-cliff) e a insere logo abaixo do marcador.
# Uso: atualizar-changelog.sh X.Y.Z
set -euo pipefail
cd "$(dirname "$0")/../.."
V="${1:?informe a versão}"
SECAO="$(mktemp)"
git cliff --config cliff.toml --unreleased --tag "v$V" --strip all > "$SECAO"
MARCADOR="<!-- novas versões entram abaixo desta linha -->"
grep -qF "$MARCADOR" CHANGELOG.md || { echo "marcador ausente no CHANGELOG.md" >&2; exit 1; }
awk -v m="$MARCADOR" -v f="$SECAO" '
  { print }
  $0 == m { print ""; while ((getline l < f) > 0) print l }
' CHANGELOG.md > CHANGELOG.md.novo
mv CHANGELOG.md.novo CHANGELOG.md
echo "CHANGELOG.md atualizado para $V"
