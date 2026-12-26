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
6. Mudou o uso? Atualize o manual [`docs/GUIA.md`](docs/GUIA.md). Recurso grande ganha
   também uma linha na tabela **Recursos** do `README.md`; se a tela mudou bastante,
   refaça os prints do README com `./scripts/prints/readme.sh` (tela virtual, sem nada
   pessoal na imagem).

## Soak (teste longo)

O workflow **Soak** (`.github/workflows/soak.yml`) roda todo domingo e sob demanda
(Actions → Soak → Run workflow, com a duração em minutos). Ele deixa o programa
ligado usando tudo ao mesmo tempo e reprova se algo travar, falhar, vazar memória
ou threads, ou se uma entrada sumir:

- **Engine** — `crates/sintonia-engine/tests/soak.rs` repete em rodadas cada recurso
  (entradas, transições, FTB, overlays, títulos, Mark In/Out, áudio, gravação,
  transmissão SRT, vertical, MultiCorder, PlayLists, automação, presets, Externa,
  Composer, configurações), em Linux e Windows (macOS opcional). Local:
  `SINTONIA_SOAK_MINUTOS=5 cargo test -p sintonia-engine --release --test soak -- --ignored --nocapture`.
- **Saídas no MediaMTX** — o workflow sobe um MediaMTX (`scripts/soak/mediamtx.sh`,
  versão em `MEDIAMTX_VERSION`) e a etapa de transmissão manda RTMP, SRT e vertical
  juntos, confere no servidor (API) que chegam vídeo e som, lê de volta pelas entradas
  RTMP e RTSP e derruba o RTMP para ver a reconexão. Local: rode o script e depois o
  soak com `SINTONIA_SOAK_MEDIAMTX=127.0.0.1`; sem essa variável a etapa fica de fora.
- **Interface** — `scripts/soak/interface.sh [minutos]` abre o programa numa tela
  virtual (Xvfb) e opera pelo teclado e pelo mouse; guarda telas, log e memória. A API
  de controle remoto fica ligada: passos `api`/`web`/`vmix` mandam comandos pela API
  própria, pela web e pelo TCP do vMix, e um cliente WebSocket
  (`scripts/soak/ws_ouvinte.py`) fica conectado o tempo todo.

**Regra: todo recurso novo ganha uma etapa no soak no mesmo PR** — uma função em
`ETAPAS` do `soak.rs` que usa o recurso de verdade, confere o resultado e deixa tudo
como encontrou (se for só de tela, ou de um crate acima da engine como a API, um
passo em `PASSOS` do `interface.sh`).

## Versões

Ninguém edita a versão na mão: use **Actions → Versionar** (patch/minor/major).
O workflow atualiza `Cargo.toml`, `Cargo.lock` e `CHANGELOG.md`, cria a tag e
publica a Release com os pacotes de Windows, macOS e Linux.

## Agentes de IA

O repositório tem agentes do Claude Code em `.claude/agents/`, um por área
(arquitetura, entradas, mixer, saídas, interface, QA, revisão de bugs de interface,
desempenho, release, documentação e README). Veja `CLAUDE.md`.
