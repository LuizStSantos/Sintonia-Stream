#!/usr/bin/env bash
# Calcula a próxima versão (SemVer) e grava em [workspace.package] do Cargo.toml.
# Uso: nova-versao.sh patch|minor|major|X.Y.Z   → imprime a nova versão.
set -euo pipefail
cd "$(dirname "$0")/../.."
ATUAL="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
IFS=. read -r MAIOR MENOR CORRECAO <<< "${ATUAL%%-*}"
case "${1:-}" in
  patch) NOVA="$MAIOR.$MENOR.$((CORRECAO + 1))" ;;
  minor) NOVA="$MAIOR.$((MENOR + 1)).0" ;;
  major) NOVA="$((MAIOR + 1)).0.0" ;;
  [0-9]*.[0-9]*.[0-9]*) NOVA="$1" ;;
  *) echo "uso: $0 patch|minor|major|X.Y.Z" >&2; exit 1 ;;
esac
# Só a primeira ocorrência (a do [workspace.package]).
perl -0pi -e "s/^version = \"\Q$ATUAL\E\"/version = \"$NOVA\"/m" Cargo.toml
# O auxiliar do Navegador é outro workspace e usa o sintonia-core por caminho:
# o Cargo.lock dele guarda essa versão (e o build usa --locked).
perl -0pi -e "s/(name = \"sintonia-core\"\nversion = \")[^\"]+\"/\${1}$NOVA\"/" apps/sintonia-navegador/Cargo.lock
echo "$NOVA"
