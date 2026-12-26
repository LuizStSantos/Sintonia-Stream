#!/usr/bin/env bash
# Mesmas verificações do CI: formatação, lint, testes e mapa do repositório.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -m unittest scripts/mapa/test_mapa.py
python3 scripts/mapa/mapa.py
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# Auxiliar do navegador (workspace à parte, ver docs/adr/0005): formatação
# sempre; lint só com o CEF já baixado (CEF_PATH), que são ~500 MB. Ele é
# compilado de verdade pelo workflow Navegador.
cargo fmt --manifest-path apps/sintonia-navegador/Cargo.toml --check
# O lock dele tem que acompanhar as dependências do sintonia-core (a Release
# compila com --locked). Desatualizado: rode `cargo metadata` na pasta dele.
cargo metadata --locked --format-version 1 --manifest-path apps/sintonia-navegador/Cargo.toml > /dev/null
if [ -n "${CEF_PATH:-}" ]; then
  cargo clippy --manifest-path apps/sintonia-navegador/Cargo.toml --locked -- -D warnings
fi
echo "Tudo certo."
