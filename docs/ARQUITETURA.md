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
                                                     tudo usa os tipos de sintonia-core
```

## Fluxo de um quadro

1. **Entrada** (`sintonia-media`): arquivos (`FileInput`: `uridecodebin`) ou fontes
   ao vivo (`CaptureInput`: câmera/placa → `decodebin`, `ndisrc` → `ndisrcdemux`,
   microfone, gerador). Os ramos comuns (`branch.rs`) convertem para RGBA na
   resolução do projeto → `appsink` publica no `FrameSlot` (arquivos sincronizados
   ao relógio; ao vivo sem sincronizar, com filas que descartam o excesso). O áudio
   vira F32 48 kHz estéreo e entra num `AudioRing` (colchão anti-jitter de 60 ms).
   Os dispositivos são descobertos por um `DeviceMonitor` sempre ligado
   (`DeviceWatcher`), que acompanha o que é plugado e as fontes NDI da rede.
   Uma entrada pode usar o áudio de outra (câmera + microfone): a engine registra
   no mixer o vídeo da câmera com o `AudioRing` do microfone, e o microfone é
   marcado como `routed` para não ser somado duas vezes.
2. **Mixer** (`sintonia-mixer::Mixer`): a cada 1/fps segundos (relógio ideal, sem
   deriva) pega o quadro mais recente de cada fonte, compõe Preview e Program
   (transição, FTB), mistura o áudio (áudio segue o vídeo, rampas anti-estalo) e
   publica Preview/Program para a UI.
3. **Saídas** (`sintonia-output`): cada `ProgramTick` (quadro + áudio do mesmo
   intervalo, com PTS exato) é empurrado em `appsrc` → encoders → mux → destino.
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

## Decisões

Veja `docs/adr/`:
- [0001 — Rust + GStreamer](adr/0001-rust-gstreamer.md)
- [0002 — Mixer próprio em vez do compositor do GStreamer](adr/0002-mixer-proprio.md)
- [0003 — Interface em egui com a identidade do Sintonia](adr/0003-interface-egui.md)

## Próximos passos sugeridos

- Entradas: câmeras/placas de captura (`mfvideosrc`/`avfvideosrc`/`v4l2src`), NDI, SRT/RTMP de entrada, captura de tela.
- Mixer em GPU (wgpu) para 1080p60/4K com muitas camadas; overlays (lower thirds, logos), multiview.
- Saídas: Externa (placa de saída / câmera virtual), MultiCorder, reconexão automática do stream.
- Windows/macOS: instaladores assinados; GStreamer embutido no `.app`.
