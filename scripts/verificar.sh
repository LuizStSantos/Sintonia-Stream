#!/usr/bin/env bash
# Mesmas verificações do CI: formatação, lint, testes e mapa do repositório.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -m unittest scripts/mapa/test_mapa.py
python3 scripts/mapa/mapa.py
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
echo "Tudo certo."
