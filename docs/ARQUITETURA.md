# Arquitetura do Sintonia Stream

## Visão geral

```
            ┌──────────────── apps/sintonia-stream (CLI, logs, janela) ───────────────┐
            │                                                                          │
            ▼                                                                          │
     sintonia-ui (egui) ──── lê EngineSnapshot / chama Engine ───▶ sintonia-engine ◀───┘
                                                                     │   │   │
                         ┌───────────────────────────────────────────┘   │   └──────────────────┐
                         ▼                                               ▼                      ▼
                 sintonia-media                                  sintonia-mixer          sintonia-output
          (1 pipeline GStreamer por entrada)              (thread em tempo real)     (1 pipeline por saída)
                         │  SourceHandle                     ▲            │ ProgramTick          │
                         └─────── vídeo RGBA + áudio f32 ────┘            └──────────────────────┘
                 sintonia-overlay ── títulos (modelos do Composer) desenhados em RGBA com
                 (sem GStreamer/egui)  transparência, como mais uma entrada; fontes de dados
                 sintonia-api ─────── controle remoto pela rede: chama a Engine (comandos) e lê
                 (threads próprias)    o estado; a UI só mostra ApiServer::status()
                 apps/sintonia-navegador ── Chromium (CEF) fora da tela, 1 processo por entrada
                 (processo à parte)     Navegador; quadros/som/eventos por TCP local → appsrc
                 sintonia-gpu ─────── placa de vídeo (wgpu): lista, escolhe e testa a placa;
                 (core, mixer, wgpu)   GpuCompositor = mixer na placa (ADR 0006)
                                                     tudo usa os tipos de sintonia-core
```

**API de controle remoto** (`sintonia-api`, ADR 0004): HTTP/WebSocket com comandos em
português (`comando.rs`) e o estado em JSON (`estado.rs`); a pasta `vmix/` só traduz
o formato do vMix (funções, XML, TCP 8099) para esse núcleo. Um supervisor segue
`Settings::api` e sobe/derruba os servidores; cada conexão tem sua thread e nada
passa pela thread da interface. Guia de uso: `docs/API.md`.

**Placa de vídeo** (`sintonia-gpu`, ADR 0006): único lugar com `wgpu` (fora o
registro das imagens da tela na interface, `gpu_screen.rs`). Lista as
placas (`scan`) e aplica a escolha de Configurações → Placa de vídeo (`choose`,
`Settings::gpu`). **Quem desenha o mixer** é um `Compositor` (`sintonia-mixer/src/
compositor.rs`): a cada quadro o mixer monta um `FrameJob` (Preview, fundo ou
transição, camadas, FTB, versões sem camadas) e o compositor devolve os quadros
prontos. O `CpuCompositor` é o de sempre (`compose.rs`); o `GpuCompositor`
(`sintonia-gpu/src/compositor.rs` + `compositor.wgsl`) faz as mesmas contas inteiras
num shader e **não espera a placa**: entrega o quadro no tique seguinte, e o mixer
segura o áudio de cada quadro até o vídeo dele chegar. Quadro sem nada para desenhar
nem passa pela placa. A engine abre a placa numa thread própria (`apply_gpu_mixer`,
ao iniciar e quando a escolha muda) e entrega o compositor com `Mixer::
set_compositor`; erro na placa = volta sozinho para o processador
(`Mixer::compositor()` diz quem desenha e por quê). Cada saída pede o seu **YUV**
(`ProgramSink::wants_yuv`): NV12 nos encoders, UYVY no NDI e no SDI, v210 no SDI de 10
bits, cada um na matriz de cor da saída. Com o mixer na placa, o tique chega com `yuv`
já convertido (`sintonia_core::yuv`, a referência) e o `OutputFeeder` troca os caps do
`appsrc` (o `videoconvert` só passa adiante); no processador vai RGBA, como sempre.
`self_test_mixer` compara tudo com o processador ponto a ponto, inclusive os três YUV.
**Entradas no YUV de origem** (fase 4): com o mixer na placa, câmeras e vídeos sobem como
chegam (NV12, I420, UYVY, YUY2) num `VideoFrame::from_yuv` (`sintonia_core::source_yuv`)
e a placa converte e encaixa (`source.wgsl`); quem lê os bytes recebe o RGBA calculado
uma vez no processador e avisa (`FrameSlot::latest`), e a entrada volta ao RGBA enquanto
alguém precisar. Os **ajustes de imagem** da entrada (cor, key, posição) também ficam
para a placa (fase 4 parte 2): o quadro sai cru com eles anotados
(`VideoFrame::adjusted`) e `look.wgsl` aplica a mesma conta de
`sintonia_core::look::draw` (a referência no processador). **Interface na placa**
(fase 2): a janela abre a placa antes de aparecer (`Engine::open_screen_gpu`) e o eframe
usa a `wgpu` nesse mesmo `Device`; o mixer copia o Preview e o Output para imagens fixas
(`GpuScreen`) e a janela as mostra direto (`sintonia-ui/src/gpu_screen.rs`, a única da
interface com tipos da `wgpu`). Enquanto ninguém mais lê (`FrameJob::rgba_preview`/
`rgba_program`), a placa não traz esses quadros de volta; a foto espera um lido de
verdade (`program_snapshot`).

**Entrada Navegador** (ADR 0005): o Chromium roda no executável auxiliar
`apps/sintonia-navegador` (workspace à parte, único lugar com `unsafe`). Para o resto
do programa é uma entrada ao vivo comum: `sintonia-media/src/browser.rs` abre o
auxiliar, recebe por TCP em 127.0.0.1 os quadros BGRA, o som e os eventos (formato em
`sintonia-core/src/navegador.rs`), empurra em dois `appsrc` e reabre o auxiliar se ele
cair. A janela "Interagir…" manda mouse e teclado por `Engine::browser_command`.

## Fluxo de um quadro

1. **Entrada** (`sintonia-media`): arquivos (`FileInput`: `uridecodebin`) ou fontes
   ao vivo (`CaptureInput`: câmera/placa → `decodebin`, `ndisrc` → `ndisrcdemux`,
   microfone, gerador). Os ramos comuns (`branch.rs`) convertem para RGBA na
   resolução do projeto → `appsink` publica no `FrameSlot` (arquivos sincronizados
   ao relógio; ao vivo sem sincronizar, com filas que descartam o excesso). Com o
   mixer na placa, cada quadro de vídeo pode seguir pelo ramo YUV em vez do RGBA (a
   placa converte; uma sonda no `tee` decide por quadro). O áudio
   vira F32 48 kHz estéreo e entra num `AudioRing` (colchão anti-jitter de 60 ms).
   Os dispositivos são descobertos por um `DeviceMonitor` sempre ligado
   (`DeviceWatcher`), que acompanha o que é plugado e as fontes NDI da rede.
   Uma entrada pode usar o áudio de outra (câmera + microfone), e várias câmeras
   podem usar o mesmo: a engine registra o vínculo no mixer
   (`Mixer::set_audio_link`). O áudio sai uma vez só, no canal do microfone, com
   peso = soma do "no ar" das câmeras dele (limitada a 1); numa transição entre
   duas delas, uma sai enquanto a outra entra e o som não cai. O áudio próprio da
   câmera é descartado, e o MultiCorder dela grava o áudio vinculado.
   **Títulos** (`sintonia-overlay::TitleInput`) são entradas sem GStreamer: uma
   thread desenha o modelo do Composer (tiny-skia + ab_glyph) no `FrameSlot` só
   quando algo muda (texto, relógio, letreiro, animação de entrada/saída).
2. **Mixer** (`sintonia-mixer::Mixer`): a cada 1/fps segundos (relógio ideal, sem
   deriva) pega o quadro mais recente de cada fonte, compõe Preview e Program
   (transição, **camadas de overlay 1–4** por cima com o efeito de cada uma, FTB),
   mistura o áudio (áudio segue o vídeo, rampas anti-estalo) e publica
   Preview/Program para a UI. Overlays marcados só no Preview vão para o Output ao
   fim da próxima transição (como no vMix).
3. **Saídas** (`sintonia-output`): cada `ProgramTick` (quadro + áudio do mesmo
   intervalo, com PTS exato) é empurrado em `appsrc` → encoders → mux → destino.
   O **MultiCorder** usa o mesmo caminho com saídas "por entrada"
   (`Mixer::add_input_sink`): no mesmo relógio, cada uma recebe o quadro cru da
   entrada e o áudio dela antes do volume.
   A **saída vertical 9:16** é mais uma saída do mixer (com as camadas de overlay
   escolhidas para ela): o `VerticalBus` (`sintonia-engine/src/engine/vertical.rs`)
   só enfileira o `ProgramTick`; a thread `sintonia-vertical` desenha o quadro em pé
   (`sintonia_mixer::vertical::render`: Recorte, Fundo desfocado, Fundo da marca ou
   Esticar) e o entrega aos destinos 9:16, à gravação "… vertical" e à prévia da UI.
   Atrasada, repete o último quadro em pé — o áudio nunca perde pedaço.
4. **UI** (`sintonia-ui`): a cada repintura lê um `EngineSnapshot` e envia texturas
   à GPU só quando o número de sequência do quadro muda.

## Threads

| Thread | Faz | Nunca |
|---|---|---|
| UI (egui) | desenha, chama `Engine` | bloqueia, faz E/S |
| `sintonia-mixer` | compõe e mistura no ritmo do vídeo | bloqueia, aloca demais |
| streaming do GStreamer (por entrada/saída) | decodifica/codifica | toca no estado da UI |
| `input-bus-N` / `output-bus` | EOS, loop, erros, estado | — |
| `sintonia-automation` | auto play/pause (eventos do mixer) | — |
| `output-finish` | finaliza gravações (EOS) em segundo plano | — |
| `sintonia-titulo` (por título) | desenha o modelo quando muda | bloqueia o mixer |
| `sintonia-dados` | busca as fontes de dados (HTTP/arquivo) e avança linhas | roda na UI |
| `sintonia-automation` | também vigia as regras de automação: horários (com fuso, pela base IANA), entrada no Output, vídeo que terminou, transmissão/gravação | executa ações demoradas |
| `sintonia-regra` (por disparo) | executa os passos de uma regra, com as esperas | trava a vigia ou a UI |
| `sintonia-vertical` | desenha a saída vertical 9:16 e a entrega aos destinos 9:16, à gravação vertical e à prévia | roda no mixer ou na UI |
| `sintonia-vertical-fundo` | decodifica a arte do "Fundo da marca" | roda na UI |
| `navegador` (por entrada Navegador) | abre o auxiliar, lê quadros/som/eventos e empurra nos `appsrc`; reabre se ele cair | toca na UI ou no mixer |
| `navegador-comandos` / `navegador-log` | manda os comandos (mouse, teclado, endereço) ao auxiliar / repassa o stderr dele ao log | bloqueia quem chamou `browser_command` |
| `sintonia-abrir-preset` / `sintonia-salvar-preset` | lê/grava o `.sintonia`; abre as entradas em paralelo (6 por vez) e as registra na ordem do arquivo | roda na UI |

**Presets** (`sintonia-core::preset`, `sintonia-engine/src/engine/preset.rs`): cada
entrada guarda de onde veio (`PresetSource`: arquivo, ao vivo com a chave e o nome do
aparelho, título com textos e ligações). Entradas se referem umas às outras pela posição
na lista, não por `InputId`. As threads de segundo plano usam uma cópia da `Engine`
sem a thread de eventos (`Engine::handle`), que não desliga nada ao sair; só a `Engine`
dona chama `shutdown` no `Drop`.

## Decisões

Veja `docs/adr/`:
- [0001 — Rust + GStreamer](adr/0001-rust-gstreamer.md)
- [0002 — Mixer próprio em vez do compositor do GStreamer](adr/0002-mixer-proprio.md)
- [0003 — Interface em egui com a identidade do Sintonia](adr/0003-interface-egui.md)
- [0004 — API de controle remoto: própria + compatível com o vMix](adr/0004-api-controle-remoto.md)
- [0005 — Entrada Navegador: Chromium embutido (CEF) num processo à parte](adr/0005-entrada-navegador.md)

## Próximos passos sugeridos

- Entradas: câmeras/placas de captura (`mfvideosrc`/`avfvideosrc`/`v4l2src`), NDI, SRT/RTMP de entrada, captura de tela.
- Miniaturas e MultiView direto da placa; 10 bits de entrada na placa; saída vertical na placa.
- Saídas: Externa (placa de saída / câmera virtual), MultiCorder, reconexão automática do stream.
- Windows/macOS: instaladores assinados; GStreamer embutido no `.app`.
