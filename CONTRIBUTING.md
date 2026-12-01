# Como contribuir

## Ambiente

- Rust (a versão fixa está em `rust-toolchain.toml`; o `rustup` instala sozinho).
- GStreamer 1.20+ com plugins base, good, bad, ugly e libav:
  - **Linux (Ubuntu/Debian):** `./scripts/ci/instalar-gstreamer-linux.sh`
  - **macOS:** `./scripts/ci/instalar-gstreamer-macos.sh 1.28.9` (instaladores oficiais)
  - **Windows:** `./scripts/ci/instalar-gstreamer-windows.ps1 -Versao 1.28.9` (PowerShell como administrador)

## Fluxo

1. Crie um branch a partir do `main` (`feat/minha-ideia`, `fix/erro-x`).
2. Commits em [Conventional Commits](https://www.conventionalcommits.org/pt-br/):
   `feat(ui): ...`, `fix(output): ...`, `docs: ...`, `ci: ...`.
3. Rode `./scripts/verificar.sh` (formatação, clippy `-D warnings`, testes).
4. Abra o PR usando o modelo; o título também segue Conventional Commits.
5. Mudança visual? Anexe prints (tema escuro e claro).

## Versões

Ninguém edita a versão na mão: use **Actions → Versionar** (patch/minor/major).
O workflow atualiza `Cargo.toml`, `Cargo.lock` e `CHANGELOG.md`, cria a tag e
publica a Release com os pacotes de Windows, macOS e Linux.

## Agentes de IA

O repositório tem agentes do Claude Code em `.claude/agents/`, um por área
(arquitetura, entradas, mixer, saídas, interface, QA e release). Veja `CLAUDE.md`.
