# Sintonia Stream — guia para a IA

Switcher de vídeo ao vivo multiplataforma (Windows, macOS, Linux) em **Rust +
GStreamer**, interface **eframe/egui 0.38** no layout clássico de produção
(estilo vMix) com a **identidade visual do Sintonia** (a mesma do Sintonia
Teleprompter). Público: operadores de produção/transmissão no Brasil — **toda
a interface, mensagens e documentação em português do Brasil**.

## Estrutura (workspace)

| Crate | Papel | Agente |
|---|---|---|
| `crates/sintonia-core` | Tipos de domínio puros (formatos, quadros, áudio, configurações, snapshots). Sem GStreamer/egui. | `arquiteto-sintonia-stream` |
| `crates/sintonia-mixer` | Preview/Program, transições, T-bar, FTB, mix de áudio. Sem GStreamer. | `mixer-producao` |
| `crates/sintonia-media` | Entradas: arquivos e ao vivo (câmeras, Blackmagic, NDI, microfones, gerador); um pipeline GStreamer por entrada. | `entradas-gstreamer` |
| `crates/sintonia-output` | Saídas: stream RTMP/SRT e gravação; encoders. | `saidas-streaming` |
| `crates/sintonia-overlay` | Títulos (modelos do Composer) e fontes de dados. Sem GStreamer/egui. | `mixer-producao` |
| `crates/sintonia-engine` | Fachada thread-safe usada pela UI; automação. | `arquiteto-sintonia-stream` |
| `crates/sintonia-api` | API de controle remoto: comandos/estado próprios (JSON, WebSocket) + camada vMix (`src/vmix/`, só traduz). Ver `docs/API.md`. | `arquiteto-sintonia-stream` |
| `crates/sintonia-gpu` | Placa de vídeo (`wgpu`): lista e escolhe a placa, mixer na placa, imagens da tela e teste contra o processador. Único lugar com `wgpu` (ADR 0006), fora `sintonia-ui/src/gpu_screen.rs`, que só registra as imagens da tela no eframe. | `desempenho-sintonia` |
| `crates/sintonia-ui` | Interface egui (tema, ícones vetoriais, painéis, diálogos). | `design-sintonia` |
| `apps/sintonia-stream` | Executável (CLI, logs, janela). | `arquiteto-sintonia-stream` |
| `apps/sintonia-navegador` | Auxiliar da entrada Navegador: Chromium (CEF) fora da tela. Workspace à parte, único com `unsafe` (ADR 0005). | `entradas-gstreamer` |

Testes de verdade (Xvfb, gravação, RTMP): agente `qa-sintonia-stream`.
Bugs de interface (rode depois de **toda** mudança de tela, antes de entregar): agente `revisor-interface`.
Desempenho e uso de recursos (processador, placa de vídeo, memória, rede): agente `desempenho-sintonia`.
CI, pacotes e versões: agente `release-multiplataforma`.
Manual (`docs/GUIA.md`), API, ADRs e notas da IA: agente `documentacao-sintonia`.
README (vitrine) e os prints dele (`scripts/prints/readme.sh`): agente `readme-sintonia`.
Detalhes: `docs/ARQUITETURA.md` e `docs/adr/`. Como contribuir: `CONTRIBUTING.md`.

## Navegação rápida (leia antes de procurar no escuro)

1. `docs/ia/onde-fica.md` — da tela e de cada recurso até o arquivo/função.
2. `python3 scripts/mapa/mapa.py --buscar "<termo>"` — acha arquivos, funções, tipos e **textos
   que aparecem na tela** (ex.: `--buscar "Quick Play"` leva à linha do botão). Atualiza o índice antes.
3. `docs/ia/mapa-do-repositorio.md` — cada arquivo com seu resumo e principais itens (gerado).
4. `docs/ia/notas-verificadas.md` — fatos já conferidos; registre ali descobertas que poupam tempo.

Leia só os trechos relevantes; não cole `docs/ia/indice.json` inteiro numa conversa. Mudou de lugar
ou criou área da tela/recurso? Atualize `onde-fica.md`. O mapa gerado é atualizado pelo
`./scripts/verificar.sh` e o CI falha se ele estiver desatualizado.

## Comandos

- `cargo run -- -i video.mp4 -i logo.png` — roda o app já com entradas
- `cargo test --workspace` — testes (os de mídia geram arquivos sintéticos com GStreamer)
- `./scripts/verificar.sh` — o mesmo que o CI (mapa, fmt, clippy `-D warnings`, testes). Rode antes de entregar.
- `SINTONIA_SOAK_MINUTOS=5 cargo test -p sintonia-engine --release --test soak -- --ignored --nocapture`
  — soak da engine (tudo em rodadas); `scripts/soak/interface.sh 5` — soak da tela no Xvfb.
  Transmissões de verdade: `scripts/soak/mediamtx.sh` sobe um MediaMTX e
  `SINTONIA_SOAK_MEDIAMTX=127.0.0.1` liga a etapa dele. O workflow **Soak** roda tudo todo
  domingo e sob demanda.
- `./scripts/build-windows.sh` — `.zip` portátil do Windows a partir do Linux.
- `./scripts/ci/instalar-gstreamer-linux.sh` — dependências no Ubuntu/Debian.

## Regras que não podem quebrar

1. **Dependências só para baixo** (ver tabela). `core` e `mixer` nunca dependem de GStreamer nem de egui.
2. **A UI nunca bloqueia**: nada de E/S, rede ou espera de pipeline na thread da interface.
3. **A thread do mixer nunca bloqueia**: `ProgramSink::push` só enfileira; locks só por microssegundos.
4. **Chave de transmissão nunca em log** nem visível fora do campo de senha.
5. **Encoders recebem 4:2:0** (I420/NV12), nunca RGBA direto.
6. **Cores só pelo `theme::color`** (temas escuro e claro); **ícones só vetoriais** (`icons.rs`), nunca emoji.
7. Sem `unsafe` (lint `forbid`) e sem `unwrap` em código de produção. Única exceção ao
   `unsafe`: o auxiliar `apps/sintonia-navegador` (fronteira com o CEF, ADR 0005).
8. Commits e títulos de PR em **Conventional Commits** (`feat:`, `fix:`…) — o CHANGELOG sai deles.
9. Versão única em `[workspace.package]` do `Cargo.toml` da raiz (use o workflow **Versionar**).
10. Mudou o uso? Atualize o manual `docs/GUIA.md` (e `docs/` se for estrutural); recurso grande
    ganha uma linha na tabela **Recursos** do `README.md` (a vitrine; o detalhe fica no guia).
11. **Recurso novo entra no soak**: uma etapa em `ETAPAS` de `crates/sintonia-engine/tests/soak.rs`
    (ou, se for só de tela, um passo em `scripts/soak/interface.sh`), no mesmo PR do recurso.
