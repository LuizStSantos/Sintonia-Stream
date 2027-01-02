# Mapa do repositório — Sintonia Stream

Índice gerado por `python3 scripts/mapa/mapa.py` (não edite à mão). É um guia de
navegação: confirme sempre no código antes de mudar algo.

## Como achar algo rápido

```sh
python3 scripts/mapa/mapa.py --buscar "Quick Play"   # texto que aparece na tela
python3 scripts/mapa/mapa.py --buscar loudness       # arquivo, função ou tipo
python3 scripts/mapa/mapa.py --buscar add_capture    # nome no código
```

- **Onde fica cada coisa da tela e de cada recurso:** `docs/ia/onde-fica.md` (escrito à mão).
- **Fatos já conferidos no código:** `docs/ia/notas-verificadas.md`.
- **Arquitetura e regras:** `docs/ARQUITETURA.md` e `CLAUDE.md`.
- **Índice completo** (símbolos e 1439 textos da tela): `docs/ia/indice.json` — não cole o JSON inteiro numa conversa.

## Linguagens

- Rust: 172 arquivos
- Markdown: 28 arquivos
- TOML: 18 arquivos
- Outro: 13 arquivos
- Shell: 12 arquivos
- YAML: 7 arquivos
- Python: 7 arquivos
- Desktop: 1 arquivos
- PowerShell: 1 arquivos

## `crates/sintonia-api/` — API de controle remoto do Sintonia Stream: HTTP/JSON, WebSocket e, para o

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `src/comando.rs` | Comandos da API própria (em português) e a execução deles na engine. | `Entrada` · `Ajuste` · `Destino` · `Comando` · `AcaoNavegador` · `Endereco` |
| `src/estado.rs` | Estado do programa para a API: uma foto tirada da engine, que vira o JSON | `Tally` · `EntradaEstado` · `DestinoEstado` · `Estado` · `ler` · `json` |
| `src/http.rs` | HTTP/1.1 simples (uma requisição por conexão) com as rotas da API própria, | `Pedido` · `cabecalho` · `param` · `parametro` · `atender` · `ler_consulta` |
| `src/lib.rs` | API de controle remoto do Sintonia Stream: HTTP/JSON, WebSocket e, para o |  |
| `src/servidor.rs` | Supervisor da API: segue `Settings::api` (liga, desliga, troca de porta ou | `ApiStatus` · `Contexto` · `ApiServer` · `ativo` · `pede_senha` · `senha_confere` |
| `src/vmix/funcoes.rs` | Funções do vMix → comandos da API própria. | `comando` |
| `src/vmix/mod.rs` | Compatibilidade com o vMix: funções (`/api?Function=…` e `FUNCTION` no | `chave` · `entrada` · `executar` |
| `src/vmix/tcp.rs` | TCP no formato do vMix (porta 8099): o que o Companion e o Stream Deck | `atender` |
| `src/vmix/xml.rs` | XML de estado no formato do vMix (`/api` sem Function e `XML` no TCP), o | `xml` · `xmltext` · `tally` · `entrada` · `exemplo` |
| `src/ws.rs` | WebSocket da API própria (`/api/v1/ws`): manda o estado assim que algo | `atender` |
| `tests/api.rs` | A API de verdade: engine com entradas, servidor em portas reais e clientes | `wait_until` · `porta_livre` · `engine` · `http` · `estado` · `comando` |

## `crates/sintonia-core/` — Tipos de domínio compartilhados por todas as crates do Sintonia Stream.

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `src/api.rs` | Configurações da API de controle remoto (HTTP, WebSocket e TCP no formato | `ApiSettings` · `has_password` |
| `src/audio.rs` | Estruturas de áudio: buffer circular com controle de jitter, controles por | `AudioRing` · `SharedAudioRing` · `AtomicF32` · `LevelMeter` · `AudioControls` · `ChannelMode` |
| `src/automation.rs` | Automação: regras "quando X, faça Y". | `AutomationSettings` · `AutomationRule` · `Trigger` · `RecordingOrigin` · `TimeTrigger` · `Step` |
| `src/camera.rs` | Formato de captura de câmeras (USB, virtuais, placas de captura genéricas): | `CameraCodec` · `CameraMode` · `CameraSetting` · `label` · `short` · `fps` |
| `src/capture.rs` | Dispositivos de captura e pedidos de entrada ao vivo. | `DeviceCategory` · `CaptureDevice` · `VideoChoice` · `StreamKind` · `AudioChoice` · `CaptureRequest` |
| `src/category.rs` | Categorias de entradas (como no vMix): 6 cores — vermelho, verde, laranja, | `CategorySettings` · `label` · `find` · `valid_category` |
| `src/center_column.rs` | Coluna central (entre o Preview e o Output): quais botões aparecem e os | `CenterColumn` · `ColumnClock` · `label` · `time_text` |
| `src/error.rs` | Erros do domínio. | `CoreResult` · `CoreError` |
| `src/format.rs` | Formatos de vídeo e áudio do projeto (resolução, taxa de quadros, taxa de amostragem). | `VideoFormat` · `AudioFormat` · `is_portrait` · `new` · `validate` · `fps` |
| `src/frame.rs` | Quadros de vídeo RGBA e a "caixa de correio" do quadro mais recente. | `SharedBytes` · `VideoFrame` · `FrameSlot` · `new` · `from_shared` · `from_yuv` |
| `src/gpu.rs` | Placa de vídeo: qual o programa usa (Configurações → Placa de vídeo). | `GpuSettings` · `GpuMode` · `chosen` · `processor` · `same_adapter` |
| `src/ids.rs` | Identificadores únicos. | `InputId` · `next` · `from_raw` · `raw` |
| `src/lib.rs` | Tipos de domínio compartilhados por todas as crates do Sintonia Stream. |  |
| `src/look.rs` | Ajustes de imagem de cada entrada (como as *Input Settings* do vMix): cor, | `InputLook` · `ColourAdjust` · `KeyMode` · `KeySettings` · `Position` · `is_neutral` |
| `src/look/draw.rs` | O desenho dos ajustes de imagem de uma entrada — cor, chroma/luma key e | `LookPlan` · `ColourLut` · `Keyer` · `Geometry` · `apply` · `new` |
| `src/loudness.rs` | Loudness do master (ITU-R BS.1770-4): padrões, alvos e estado medido. | `LoudnessStandard` · `LoudnessTarget` · `LoudnessMode` · `LoudnessConfig` · `LoudnessStatus` · `label` |
| `src/navegador.rs` | Conversa entre o Sintonia e o programa auxiliar do navegador | `Inicio` · `Comando` · `AcaoMouse` · `Botao` · `Mouse` · `AcaoTecla` |
| `src/ndi.rs` | NDI: as saídas da Externa (várias ao mesmo tempo, cada uma com nome na | `NdiOutput` · `NdiQuality` · `fps_label` · `main` · `title` · `size` |
| `src/overlay.rs` | Overlays (grafismos): modelos do Composer, camadas, animações, campos e | `Rgba` · `LayerKind` · `VideoFit` · `Shape` · `TextAlign` · `FontFamily` |
| `src/preset.rs` | Preset: a "base" de uma produção num arquivo (como o *Save Preset* do vMix). | `Preset` · `PresetProject` · `PresetInput` · `PresetSource` · `PresetVideo` · `PresetAudio` |
| `src/redact.rs` | Endereços de transmissão sem segredos, para a tela e o log. | `UrlInUse` · `safe_url` · `hide_url_secrets` · `url_in_use` · `hide_urls_in_use` |
| `src/safe_area.rs` | Áreas seguras (como no vMix): guias sobre o Preview/Output para não pôr | `SafeAreaMode` · `SafeAreaSettings` · `FrameRect` · `VerticalMapping` · `SocialZone` · `label` |
| `src/sdi.rs` | Saídas SDI/HDMI das placas Blackmagic DeckLink: os formatos que as placas | `SdiResolution` · `SdiMode` · `ExternalSource` · `SdiOutput` · `SdiDevice` · `label` |
| `src/settings.rs` | Configurações persistentes do aplicativo (arquivo `settings.toml`). | `Settings` · `PresetSettings` · `InterfaceSettings` · `FullscreenSettings` · `AudioSettings` · `MonitorSettings` |
| `src/source_yuv.rs` | Quadro de uma entrada no formato de origem (ADR 0006, fase 4). | `SourceLayout` · `Field` · `YuvRange` · `Fit` · `SourcePlane` · `ToRgb` |
| `src/state.rs` | Snapshots de estado consumidos pela interface. | `InputKind` · `PlaybackState` · `InputInfo` · `OutputState` · `OutputInfo` · `TransitionStatus` |
| `src/time.rs` | Utilitários de tempo para exibição. | `format_hms` · `format_hms_cs` |
| `src/transition.rs` | Tipos de transição entre Preview e Program. | `TransitionKind` · `TransitionConfig` · `ClickAction` · `label` · `new` · `duration` |
| `src/vertical.rs` | Saída vertical 9:16 (Instagram, TikTok, YouTube Shorts, Kwai): um 2º Output | `VerticalModel` · `VerticalPosition` · `VerticalSettings` · `StreamFormat` · `label` · `hint` |
| `src/yuv.rs` | Quadros YUV prontos para as saídas. | `YuvMatrix` · `YuvLayout` · `YuvPlane` · `YuvFormat` · `YuvFrame` · `for_height` |

## `crates/sintonia-engine/` — Fachada única usada pela interface. Orquestra:

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `examples/consumo.rs` | Mede o processador gasto pela engine, por thread (só Linux: lê `/proc`). | `threads` · `measure` · `main` |
| `examples/linha_do_tempo_audio.rs` | Diagnóstico: mostra, a cada 250 ms, o nível do master desde a abertura. | `main` |
| `src/engine.rs` | Implementação da engine. | `CameraFormatInfo` · `Diagnostics` · `MonitorInfo` · `EngineSnapshot` · `VerticalStatus` · `Engine` |
| `src/engine/automation.rs` | Automação: vigia horários e acontecimentos (entrada no Output, vídeo que | `AutomationLogEntry` · `ScreenRequest` · `AutomationStatus` · `AutomationState` · `FinishedRecordings` · `begin` |
| `src/engine/gpu.rs` | Placa de vídeo (ADR 0006): listar as placas, testar a escolhida e pôr o | `GpuStatus` · `GpuState` · `ScreenLink` · `gpu_status` · `open_screen_gpu` · `gpu_screen` |
| `src/engine/preset.rs` | Presets: salvar a produção (entradas, propriedades, Preview/Output, PlayList) | `PresetEvent` · `PresetProgress` · `PresetState` · `preset` · `current_preset` · `request_save_preset` |
| `src/engine/vertical.rs` | Saída vertical 9:16: um "barramento" registrado no mixer como mais uma | `VerticalBus` · `attach` · `detach` · `has_outputs` · `apply_vertical` · `ensure_vertical` |
| `src/error.rs` | Erros da engine. | `EngineResult` · `EngineError` |
| `src/lib.rs` | Fachada única usada pela interface. Orquestra: |  |
| `src/overlays.rs` | Títulos (entradas feitas com modelos do Composer), as fontes de dados que os | `TitleEntry` · `TitleFields` · `Pending` · `Overlays` · `new` · `id` |
| `src/playlist.rs` | PlayList (como no vMix): entradas que vão ao Output uma depois da outra, cada | `PlaylistItem` · `PlaylistOptions` · `Playlist` · `PlaylistStatus` · `PlaylistState` · `new` |
| `src/source.rs` | Entradas de arquivo e ao vivo atrás de uma interface única. | `Source` · `id` · `set_title` · `moving_video` · `source_handle` · `thumbnail` |
| `tests/automation.rs` | Automação: regras "quando X, faça Y" de verdade (exige GStreamer). | `wait_until` · `engine` · `bars` · `fake_api` · `rule` · `input_on_air_turns_overlay_on_and_off` |
| `tests/capture.rs` | Entradas ao vivo pela engine: gerador, áudio de outra entrada e dispositivos. | `wait_until` · `settings` · `master_peak` · `camera_uses_microphone_audio_only_when_on_air` · `video_input_uses_sound_of_another_video_input` · `camera_request_can_link_existing_input_directly` |
| `tests/devices.rs` | Vários engines no mesmo processo (como nos testes, que rodam em paralelo): | `wait_until` · `settings` · `engines_open_and_close_device_monitors_together` |
| `tests/engine.rs` | Teste ponta a ponta: arquivos reais → mixer → gravação (exige GStreamer). | `temp_dir` · `wait_until` · `settings` · `produce_record_and_automate` · `streaming_without_destination_is_an_error` · `removing_input_on_air_goes_black` |
| `tests/images.rs` | Fotos de qualquer tamanho e proporção viram entrada e overlay (exige GStreamer). | `wait_until` · `photos_with_other_aspect_ratios_open_as_input_and_overlay` |
| `tests/multicorder_playlist.rs` | MultiCorder (uma gravação por entrada) e PlayList (entradas em sequência). | `temp_dir` · `wait_until` · `settings` · `generator` · `multicorder_records_each_marked_input_and_output` · `multicorder_without_marked_inputs_is_an_error` |
| `tests/overlays.rs` | Overlays no modelo do vMix: qualquer entrada nas camadas 1–4 e títulos | `wait_until` · `settings` · `lit` · `title_is_an_input_that_goes_on_overlay_channels` · `title_fields_follow_selected_row_of_data_source` · `model_bindings_prebind_new_titles_and_composer_plays` |
| `tests/presets.rs` | Presets: salvar a produção num arquivo e abrir de novo (exige GStreamer). | `temp_dir` · `settings` · `next_event` · `save` · `save_and_open_the_daily_production` · `missing_vt_is_reported_and_the_rest_opens` |
| `tests/soak.rs` | Soak: liga quase tudo da engine e repete por vários minutos, procurando | `soak` · `new` · `id` · `wait_media_ready` · `tidy` · `mixer_frames` |
| `tests/vertical.rs` | Saída vertical 9:16 de verdade: prévia, gravação "… vertical", destino 9:16 | `wait_until` · `temp_dir` · `settings` · `bars` · `vertical_preview_and_recording_next_to_the_normal_one` · `rule` |

## `crates/sintonia-gpu/` — Placa de vídeo do Sintonia Stream (ADR 0006).

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `examples/memoria.rs` | Memória do processo ao abrir a placa e testar várias vezes seguidas | `rss_mb` · `blend` · `main` |
| `src/adapter.rs` | Placas de vídeo do computador e a escolha de qual usar. | `GpuKind` · `GpuAdapter` · `GpuScan` · `Choice` · `label` · `draws_window` |
| `src/blend.rs` | Placa aberta ([`GpuContext`]) e o Fade feito nela ([`GpuBlender`]). | `GpuContext` · `ScreenDevice` · `GpuBlender` · `open` · `adapter` · `same_device` |
| `src/blend.wgsl` |  |  |
| `src/compositor.rs` | Mixer na placa de vídeo (ADR 0006, fase 3). | `GpuCompositor` · `into_compositor` · `screen` · `screen_frame` · `finish` |
| `src/compositor.wgsl` |  |  |
| `src/compositor/vertical.rs` | A saída vertical 9:16 na placa ([`VerticalJob`] do mixer). | `VerticalReads` · `VerticalGpu` · `Stage` · `new` · `bind` · `encode` |
| `src/lib.rs` | Placa de vídeo do Sintonia Stream (ADR 0006). | `GpuError` · `GpuResult` |
| `src/look.wgsl` |  |  |
| `src/screen.rs` | As imagens da tela (fase 2 do ADR 0006). | `ScreenMonitor` · `GpuScreen` · `index` · `new` · `size` · `view` |
| `src/selftest.rs` | Teste da placa: o mesmo Fade na placa e no processador, comparado ponto a | `SelfTestReport` · `passed` · `self_test` · `self_test_mixer` · `test_pattern` |
| `src/source.wgsl` |  |  |
| `src/vertical.wgsl` |  |  |

## `crates/sintonia-media/` — Entradas de mídia baseadas em GStreamer: arquivos ([`FileInput`]) e fontes

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` | Utilitários para gerar mídia sintética em testes de outras crates. |  |
| `examples/depurar_ao_vivo.rs` | Diagnóstico: fluxo de áudio/vídeo de uma entrada ao vivo (gerador). | `main` |
| `examples/depurar_loop.rs` | Diagnóstico: imprime o estado de uma entrada em loop a cada 50 ms. | `main` |
| `examples/fluxo_audio.rs` | Diagnóstico: consome o áudio de uma entrada em tempo real e mostra quantas | `main` |
| `examples/listar_dispositivos.rs` | Lista os dispositivos de captura encontrados (câmeras, Blackmagic, NDI, áudio). | `main` |
| `src/branch.rs` | Ramos comuns a todas as entradas. | `Branches` · `Heads` · `video_caps` · `on_pad_added` · `attach_video` · `attach_audio` |
| `src/browser.rs` | Entrada **Navegador**: o Chromium roda no auxiliar `sintonia-navegador`, | `BrowserSpec` · `Fontes` · `BrowserLink` · `helper_path` · `available` · `url_host` |
| `src/camera.rs` | Câmeras: os modos que cada uma anuncia (tamanho, fps, codificação), as | `modes_from_caps` · `caps_for` · `rename_pixel_aliases` · `describe_caps` |
| `src/capture.rs` | Entrada ao vivo: câmera (USB, virtual), Blackmagic, NDI, microfone ou gerador. | `LiveVideo` · `LiveAudio` · `LiveSpec` · `CaptureInput` · `open` · `signal` |
| `src/devices.rs` | Descoberta de dispositivos de captura (câmeras, placas, NDI, áudio). | `DeviceHandle` · `DeviceWatcher` · `name` · `start` · `devices` |
| `src/error.rs` | Erros das entradas de mídia. | `MediaResult` · `MediaError` |
| `src/fields.rs` | O segundo campo dos quadros entrelaçados que vão para a placa. | `SecondField` · `new` · `schedule` · `cancel` |
| `src/file_input.rs` | Entrada de arquivo (vídeo, imagem ou áudio). | `FileInput` · `detect_kind` · `open` · `id` · `path` · `title` |
| `src/lib.rs` | Entradas de mídia baseadas em GStreamer: arquivos ([`FileInput`]) e fontes | `init` · `gstreamer_version` · `capture_support` · `missing_elements` |
| `src/testing.rs` | Geração de mídia sintética para testes (feature `test-utils`). | `write_test_clip` · `write_interlaced_clip` · `write_test_image` |
| `src/util.rs` | Utilitários GStreamer internos. | `YuvSample` · `make` · `limit_decoder_threads` · `photo_uses_software_decoder` · `is_hardware_decoder` · `rgba_caps` |
| `tests/capture.rs` | Testes de integração das entradas ao vivo (exigem GStreamer instalado). | `wait_until` · `drain_peak` · `generator_delivers_live_video_and_tone` · `audio_only_and_video_only_inputs` · `rejects_embedded_audio_without_video` · `device_watcher_lists_and_opens_audio_device` |
| `tests/devices.rs` | Monitores de dispositivos ligando e desligando ao mesmo tempo em várias | `device_watchers_start_and_stop_in_parallel` |
| `tests/file_input.rs` | Testes de integração da entrada de arquivo (exigem GStreamer instalado). | `temp_dir` · `wait_until` · `video_clip_prerolls_plays_and_ends` · `looping_clip_keeps_playing` · `marks_play_only_the_chosen_part` · `image_input_shows_frame` |

## `crates/sintonia-mixer/` — Mixer de vídeo e áudio em tempo real, no modelo Preview/Program do vMix.

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `src/compose.rs` | Composição de quadros: transições e Fade To Black. | `ease_in_out` · `compose` · `overlay` · `overlay_effect` · `blend` · `wipe` |
| `src/compositor.rs` | Quem desenha cada quadro do mixer (ADR 0006, fase 3): o processador, sempre | `LayerJob` · `BaseJob` · `FrameJob` · `FrameOutput` · `CompositorInfo` · `Compositor` |
| `src/lib.rs` | Mixer de vídeo e áudio em tempo real, no modelo Preview/Program do vMix. |  |
| `src/look.rs` | Ajustes de imagem de cada entrada — cor, chroma/luma key e posição (zoom, | `LookControl` · `sample_color` · `auto_key_color` · `new` · `look` · `is_neutral` |
| `src/loudness.rs` | Loudness do master: medição ITU-R BS.1770-4 (via `ebur128`), normalização | `LoudnessProcessor` · `new` · `set_config` · `reset` · `normalize` · `limit_and_measure` |
| `src/mixer.rs` | Thread do mixer e sua API de controle. | `MixerError` · `MixerEvent` · `Mixer` · `start` · `set_compositor` · `compositor` |
| `src/sink.rs` | Contrato das saídas que recebem o Program. | `SinkId` · `ProgramTick` · `ProgramSink` |
| `src/source.rs` | Ponto de conexão entre uma entrada e o mixer. | `SourceHandle` · `new` · `mixer_on_gpu` · `delivers_raw` · `delivers_fields` |
| `src/vertical.rs` | Saída vertical 9:16: transforma o quadro deitado do Output num quadro em | `Scale` · `Blur` · `Backdrop` · `Plan` · `VerticalJob` · `VerticalFrame` |

## `crates/sintonia-output/` — Saídas do Program baseadas em GStreamer: **Stream** (RTMP/RTMPS e SRT),

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `src/decklink.rs` | Saídas das placas Blackmagic DeckLink presentes no computador (para escolher | `probe_decklink_outputs` · `decklink_outputs` |
| `src/encoder.rs` | Seleção e configuração de encoders H.264/AAC por plataforma. | `VideoEncoderSpec` · `AudioEncoderSpec` · `available_video_encoders` · `available_audio_encoders` · `select_video_encoder` · `select_audio_encoder` |
| `src/error.rs` | Erros das saídas. | `OutputResult` · `OutputError` |
| `src/lib.rs` | Saídas do Program baseadas em GStreamer: **Stream** (RTMP/RTMPS e SRT), |  |
| `src/monitor.rs` | Monitor de áudio: toca o master nos fones/caixas do computador | `MonitorFeeder` · `AudioMonitor` · `probe_audio_outputs` · `audio_output_devices` · `start` · `feeder` |
| `src/pipeline.rs` | Pipeline de saída: appsrc → encoders → mux → destino. | `OutputTarget` · `OutputConfig` · `OutputFeeder` · `OutputPipeline` · `is_raw` · `is_live_stream` |
| `tests/recording.rs` | Testes de integração das saídas (exigem GStreamer + x264/openh264 + AAC). | `encoders_available` · `one_at_a_time` · `temp_dir` · `wait_until` · `mixer_on_air` · `record` |

## `crates/sintonia-overlay/` — Overlays (grafismos) do Sintonia Stream, no modelo do composer do NoAr:

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `examples/custo_modelo.rs` | Mede quanto custa desenhar um modelo com camadas Entrada (o que a thread do | `main` |
| `examples/desenhar_modelo.rs` | Desenha os modelos de exemplo em PNG (para conferir o visual sem abrir o app). | `main` |
| `src/data.rs` | Fontes de dados dos overlays: CSV (inclui Google Sheets), RSS/Atom e JSON. | `fetch` · `google_sheets_csv_url` · `google_sheet_tabs` · `parse_sheet_tabs` · `google_sheets_gviz_url` · `parse_csv` |
| `src/feeds.rs` | Quadros das entradas para as camadas **Entrada** dos modelos do Composer | `InputFeeds` · `new` · `set` · `frame` · `stamp` · `len` |
| `src/fonts.rs` | Fontes dos títulos: as embutidas (as mesmas da interface do Sintonia) e as | `Fonts` · `TextFont` · `get` · `font` · `text_font` · `scan_system_fonts` |
| `src/hub.rs` | Atualiza as fontes de dados numa thread própria (nunca na UI) e guarda os | `DataHub` · `start` · `set_sources` · `refresh` · `version` · `status` |
| `src/lib.rs` | Overlays (grafismos) do Sintonia Stream, no modelo do composer do NoAr: |  |
| `src/package.rs` | Levar modelos do Composer para outro computador: um arquivo | `PackageError` · `Exported` · `export_models` · `import_models` |
| `src/render.rs` | Desenho de um modelo do Composer num quadro RGBA transparente. | `Phase` · `Renderer` · `in_duration` · `out_duration` · `has_motion` · `has_scroll` |
| `src/still.rs` | Prévia de um modelo (a tela do Composer) desenhada fora da thread da UI. | `StillRenderer` · `start` · `request` · `play` · `stop` · `is_playing` |
| `src/title.rs` | Entrada de título: um modelo do Composer desenhado numa thread própria, | `TitleInput` · `start` · `slot` · `thumbnail` · `model` · `values` |

## `crates/sintonia-ui/` — Interface gráfica do Sintonia Stream, inspirada no layout clássico de

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `assets/fonts/OFL-IBMPlex.txt` |  |  |
| `assets/fonts/OFL-SpaceGrotesk.txt` |  |  |
| `src/app.rs` | Aplicativo egui: estado da interface e montagem do layout. | `SintoniaApp` · `new` · `save_interface` · `input_label` · `add_files` · `pick_files` |
| `src/automation.rs` | Janela Automação: regras "quando X, faça Y" (horário com fuso, entrada no | `AutomationUi` · `open_automation` · `automation_window` · `automation_indicator` |
| `src/browser.rs` | Janela "Interagir" da entrada Navegador: barra de endereço, voltar, | `BrowserWindow` · `new` · `open_browser_window` · `browser_window` |
| `src/dialogs/add_input.rs` | Janela "Adicionar Entrada" (estilo vMix): Arquivo, Câmera, Blackmagic, NDI, | `AddTab` · `AddInputDialog` · `new` · `tab` · `show` |
| `src/dialogs/api.rs` | Página "Controle remoto (API)" da janela Configurações: liga a API | `ApiPanel` · `new` · `page` |
| `src/dialogs/camera_format.rs` | Tamanho, quadros por segundo e formato de uma câmera: os três menus usados | `picker` |
| `src/dialogs/external.rs` | Janela Externa (engrenagem ao lado do botão), no molde da Transmissão: à | `ExternalDialog` · `new` · `show` |
| `src/dialogs/fullscreen.rs` | Configurações → Tela cheia: em qual monitor a Tela cheia de retorno (o | `page` |
| `src/dialogs/gpu.rs` | Configurações → Placa de vídeo: qual placa o programa usa (como o | `page` |
| `src/dialogs/loudness.rs` | Janela "Loudness do Master": medidores e leituras BS.1770. | `show` |
| `src/dialogs/mod.rs` | Janelas: Transmissão, Gravação, Configurações e Loudness do master. | `Dialogs` · `open_vertical_window` · `open_external_dialog` · `open_multicorder_dialog` · `open_add_input` · `open_stream_dialog` |
| `src/dialogs/multicorder.rs` | Janela MultiCorder (engrenagem ao lado do botão): quais entradas gravar, | `MultiCorderDialog` · `new` · `show` |
| `src/dialogs/project_format.rs` | Formato do projeto: a pergunta da primeira vez no computador (como no | `first_run_dialog` · `reopen_dialog` |
| `src/dialogs/recording.rs` | Janela Gravação. | `RecordingDialog` · `new` · `show` |
| `src/dialogs/settings.rs` | Janela Configurações: menu lateral com páginas (como o vMix). | `SettingsPage` · `SettingsDialog` · `new` · `discard` · `show` |
| `src/dialogs/stream.rs` | Janela Transmissão (5 destinos, no fluxo do vMix). | `StreamDialog` · `status_line` · `new` · `show` |
| `src/dialogs/unsaved.rs` | "Salvar as mudanças?" — o mesmo comportamento no X de toda janela com | `CloseStep` · `close_step` |
| `src/dialogs/vertical.rs` | Página "Saída vertical" da janela Configurações: liga a vertical, escolhe o | `VerticalPanel` · `new` · `draft` · `mark_saved` · `revert` · `sync` |
| `src/gpu_screen.rs` | A janela na placa de vídeo (fase 2 do ADR 0006). | `GpuMonitors` · `forced_opengl` · `new` · `adapter_name` · `frame` |
| `src/icons.rs` | Ícones vetoriais desenhados com o `Painter` do egui. | `Icon` · `kind_icon` · `paint` |
| `src/kit.rs` | Peças visuais das janelas de produção (PlayList, MultiCorder, Camadas de | `card` · `paint_chip` · `paint_chip_right` · `status_pill` · `video_thumb` · `progress` |
| `src/lib.rs` | Interface gráfica do Sintonia Stream, inspirada no layout clássico de | `StartInfo` · `RunError` · `native_options` · `run` |
| `src/menu.rs` | Itens de menu padronizados (barra de menus, menus de contexto e popups). | `MenuItem` · `new` · `icon` · `selected` · `swatch` · `toggle` |
| `src/monitor_names.rs` | Nomes dos aparelhos ("DELL P2419H", "LG TV") para escolher o monitor da | `device_names` · `device_names` |
| `src/overlay/channels.rs` | Janela "Camadas de overlay" (a Overlay Settings do vMix): um cartão por | `channels_window` |
| `src/overlay/composer.rs` | Composer: cria e edita modelos de overlay (camadas de texto, forma, imagem, | `ComposerState` · `select_model` · `close_preview` · `clear_history` · `composer_window` |
| `src/overlay/composer/canvas.rs` | Tela do Composer: o desenho do modelo (o mesmo renderizador que vai ao | `GuideDrag` · `snap` · `composer_canvas` |
| `src/overlay/composer/history.rs` | Desfazer e refazer no Composer (Ctrl+Z; Ctrl+Shift+Z ou Ctrl+Y). | `Gesture` · `History` · `record` · `undo` · `redo` · `can_undo` |
| `src/overlay/editor.rs` | Editor de título (como o Title Editor do vMix): o texto de cada campo da | `TitleEditor` · `new` · `title_editor_window` |
| `src/overlay/mod.rs` | Overlays no modelo do vMix: as 4 camadas recebem qualquer entrada (botões | `OverlayUi` · `list_row` · `to_color32` · `from_color32` · `overlay_windows` · `open_title_editor` |
| `src/overlay/rows.rs` | Escolher a linha (registro) de uma fonte de dados direto pelo valor: um | `Pick` · `row_picker` |
| `src/overlay/sources.rs` | Janela "Fontes de dados": CSV/Google Sheets, RSS/Atom e JSON que preenchem | `sources_window` |
| `src/panels/audio_mixer.rs` | Mixer de áudio no modelo do vMix: cada canal é uma caixa do mesmo tamanho | `audio_mixer` · `audio_mixer_collapsed` |
| `src/panels/bottom_bar.rs` | Barra inferior (modelo do vMix): Adicionar Entrada, Gravar, Transmitir (com | `bottom_bar` · `status_bar` · `collect_photo` |
| `src/panels/categories.rs` | Categorias de entradas (como no vMix): à esquerda das entradas, "Todas", as | `InputFilter` · `shows` · `category_strip` · `input_search_row` · `empty_filter_text` |
| `src/panels/input_look.rs` | Configurações da entrada (como as *Input Settings* do vMix), numa janela | `PropsTab` · `input_settings_window` · `has_image` |
| `src/panels/input_windows.rs` | Janelas de cada entrada: propriedades (engrenagem) e monitor (tela própria). | `audio_candidates` · `input_numbers` · `input_windows` · `general_tab` · `audio_tab` |
| `src/panels/inputs.rs` | Lista de entradas: caixas no modelo do vMix (miniatura, tally e duas fileiras | `inputs_area` · `drag_ghost` · `input_title` |
| `src/panels/menu_bar.rs` | Barra superior: marca, menus e indicadores de "no ar". | `menu_bar` |
| `src/panels/mod.rs` | Painéis da janela principal. |  |
| `src/panels/playlist.rs` | Janela PlayList (engrenagem ao lado do botão), como no vMix: várias listas | `playlist_window` · `playlist_pick_valid` |
| `src/panels/production.rs` | Área de produção: monitor de Preview, painel de transições e monitor de Output. | `production_height` · `production_splitter` · `production_area` |
| `src/picker.rs` | Janelas de escolha de arquivos/pastas do sistema, fora da thread da interface. | `Picker` · `busy` · `pick_media_files` · `pick_image` · `pick_preset` · `save_preset` |
| `src/platform.rs` | Integrações com o sistema operacional. | `open_folder` |
| `src/presets.rs` | Presets na interface (como o *Save/Open Preset* do vMix): itens do menu | `PresetUi` · `preset_open_dialog` · `preset_save` · `preset_save_as` · `preset_open` · `preset_new` |
| `src/safe_areas.rs` | Áreas seguras sobre os monitores (como no vMix) e a guia da vertical 9:16: | `paint_guides` · `paint_vertical_guide` · `paint_social_zones` · `paint_safe_areas` · `safe_area_menu` · `button_tip` |
| `src/screens.rs` | Telas extras (como a "Fullscreen" do vMix): o Output, o Preview, o MultiView | `ScreenSource` · `FullScreen` · `Place` · `MonitorKey` · `MonitorChoice` · `Screens` |
| `src/shortcuts.rs` | Atalhos de teclado (ativos quando nenhum campo de texto tem o foco). | `handle_shortcuts` |
| `src/textures.rs` | Cache de texturas: envia quadros para a GPU somente quando mudam. | `TextureCache` · `update_preview` · `update_program` · `update_thumb` · `update_monitor` · `update_composer` |
| `src/theme.rs` | Identidade visual do Sintonia aplicada ao Sintonia Stream. | `Paleta` · `paleta` · `tema_claro` · `bg` · `panel` · `panel_2` |
| `src/toasts.rs` | Notificações temporárias no canto da tela. | `ToastKind` · `Toasts` · `info` · `notice` · `error` · `show` |
| `src/widgets.rs` | Widgets customizados: botões de switcher, medidores, T-bar, barra de mídia. | `CenteredWindow` · `HeaderChip` · `VirgulaDecimal` · `split_button` · `paint_icon_text` · `labeled_button` |

## `apps/sintonia-navegador/` — Auxiliar da entrada **Navegador** do Sintonia Stream: roda o Chromium (CEF)

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `.cargo/config.toml` | Windows: runtime do C embutido no executável (/MT), sem depender do |  |
| `Cargo.toml` | Versão interna: o produto é versionado só no Cargo.toml da raiz. O auxiliar |  |
| `build.rs` | Linux: o libcef fica ao lado do executável, então ele procura lá primeiro | `main` |
| `src/main.rs` | Auxiliar da entrada **Navegador** do Sintonia Stream: roda o Chromium (CEF) | `ler` · `numero` · `travar` · `quadro` · `mensagem` · `evento` |
| `windows/sintonia-navegador.exe.manifest` |  |  |

## `apps/sintonia-stream/` — Sintonia Stream — ponto de entrada do aplicativo.

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `Cargo.toml` |  |  |
| `build.rs` | Script de build do executável. | `main` |
| `src/main.rs` | Sintonia Stream — ponto de entrada do aplicativo. | `init_logging` · `remove_old_logs` · `install_crash_report` · `mark_running` · `shutdown_step` · `watch_shutdown` |

## `(raiz)/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `.editorconfig` |  |  |
| `.gitignore` |  |  |
| `CHANGELOG.md` | Changelog |  |
| `CLAUDE.md` | Sintonia Stream — guia para a IA |  |
| `CONTRIBUTING.md` | Como contribuir |  |
| `Cargo.toml` | O auxiliar do navegador (Chromium/CEF) é um workspace à parte: compila com |  |
| `README.md` | Sintonia Stream |  |
| `SECURITY.md` | Segurança |  |
| `cliff.toml` | Configuração do git-cliff (gera o CHANGELOG a partir dos commits). |  |
| `clippy.toml` | unwrap/expect são aceitos em testes; em código de produção o lint fica ativo. |  |
| `rust-toolchain.toml` | Toolchain fixa para builds reproduzíveis. Ao atualizar, mude também |  |
| `rustfmt.toml` |  |  |

## `.cargo/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `config.toml` | O GStreamer.framework oficial do macOS usa @rpath: executáveis e testes |  |

## `.claude/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `agents/arquiteto-sintonia-stream.md` |  |  |
| `agents/desempenho-sintonia.md` | Como o vídeo anda (onde o processador vai) |  |
| `agents/design-sintonia.md` |  |  |
| `agents/documentacao-sintonia.md` | O que é de cada arquivo |  |
| `agents/entradas-gstreamer.md` |  |  |
| `agents/mixer-producao.md` |  |  |
| `agents/qa-sintonia-stream.md` |  |  |
| `agents/readme-sintonia.md` | Estrutura (mantenha nesta ordem) |  |
| `agents/release-multiplataforma.md` |  |  |
| `agents/revisor-interface.md` | Roteiro de toda revisão |  |
| `agents/saidas-streaming.md` |  |  |

## `.github/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `ISSUE_TEMPLATE/problema.md` |  |  |
| `ISSUE_TEMPLATE/sugestao.md` |  |  |
| `dependabot.yml` | Atualizações de dependências (uma vez por semana, agrupadas). |  |
| `pull_request_template.md` | O que muda |  |
| `workflows/ci.yml` | Integração contínua do Sintonia Stream. |  |
| `workflows/navegador.yml` | Compila o auxiliar da entrada Navegador (apps/sintonia-navegador: o Chromium |  |
| `workflows/pr-titulo.yml` | O título do PR vira a mensagem do squash-merge, e o CHANGELOG é gerado a |  |
| `workflows/release.yml` | Compila e publica o Sintonia Stream para Windows, macOS e Linux. |  |
| `workflows/soak.yml` | Soak: deixa o Sintonia Stream rodando bastante tempo, usando tudo, para achar |  |
| `workflows/version.yml` | Versionamento: sobe a versão (SemVer), gera o CHANGELOG a partir dos |  |

## `docs/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `API.md` | API de controle remoto |  |
| `ARQUITETURA.md` | Arquitetura do Sintonia Stream |  |
| `GUIA.md` | Guia de uso do Sintonia Stream |  |
| `adr/0001-rust-gstreamer.md` | 0001 — Rust + GStreamer |  |
| `adr/0002-mixer-proprio.md` | 0002 — Mixer próprio em vez do `compositor` do GStreamer |  |
| `adr/0003-interface-egui.md` | 0003 — Interface em egui com a identidade do Sintonia |  |
| `adr/0004-api-controle-remoto.md` | 0004 — API de controle remoto: própria + compatível com o vMix |  |
| `adr/0005-entrada-navegador.md` | 0005 — Entrada Navegador: Chromium embutido (CEF) num processo à parte |  |
| `adr/0006-video-na-placa-de-video.md` | 0006 — Vídeo processado na placa de vídeo |  |

## `packaging/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `linux/deb-com-navegador.sh` | Põe a pasta navegador/ (entrada Navegador: o auxiliar com o Chromium) dentro |  |
| `linux/instalar.sh` | Instala o Sintonia Stream para o usuário atual (sem sudo): |  |
| `linux/sintonia-stream.desktop` |  |  |
| `macos/Info.plist` |  |  |
| `macos/LEIA-ME.txt` |  |  |
| `macos/criar-app.sh` | Monta "Sintonia Stream.app" a partir do executável (uso: criar-app.sh <executavel>). |  |
| `windows/LEIA-ME.txt` |  |  |

## `scripts/`

| Arquivo | O que tem | Principais itens |
|---|---|---|
| `build-windows.sh` | Gera o Sintonia Stream PORTÁTIL para Windows a partir do Linux (compilação |  |
| `ci/instalar-gstreamer-linux.sh` | Instala o GStreamer (bibliotecas de desenvolvimento + plugins) e as |  |
| `ci/instalar-gstreamer-macos.sh` | Instala o GStreamer oficial (runtime + devel, binário universal) no macOS. |  |
| `ci/instalar-gstreamer-windows.ps1` | Instala o GStreamer oficial (MSVC x86_64, runtime + devel) no Windows. |  |
| `ci/travamentos-macos.py` | Mostra os relatórios de travamento do macOS (~/Library/Logs/DiagnosticReports/*.ips) |  |
| `mapa/mapa.py` | Mapa do repositório do Sintonia Stream: índice de arquivos, símbolos e textos da tela. | `elegivel` · `arquivos_candidatos` · `ler_indice` · `resumo` · `simbolos` · `textos_da_tela` |
| `mapa/test_mapa.py` | Testes do mapa do repositório (python3 -m unittest scripts/mapa/test_mapa.py). | `test_resumo_rust_ignora_titulo` · `test_simbolos_rust` · `test_textos_da_tela` · `test_elegivel` |
| `package/gstreamer_portatil.py` | Monta a pasta PORTÁTIL do Sintonia Stream para Windows. | `importacoes` · `deslocamento` · `texto` · `eh_do_sistema` · `main` |
| `package/navegador.py` | Monta a pasta `navegador/` do pacote: o auxiliar da entrada Navegador | `runtime` · `pasta_do_cef` · `main` |
| `prints/midia.py` | Mídias de exemplo para os prints do README (scripts/prints/readme.sh). | `degrade` · `luzes` · `estudio` · `palco` · `campo` · `fonte` |
| `prints/readme.sh` | Prints do README (docs/imagens/*.png), sempre do mesmo jeito: mídias | `encerrar` · `configuracoes` · `api` · `janela` · `abrir` · `cena` |
| `release/atualizar-changelog.sh` | Gera a seção da versão no CHANGELOG.md a partir dos commits desde a última |  |
| `release/nova-versao.sh` | Calcula a próxima versão (SemVer) e grava em [workspace.package] do Cargo.toml. |  |
| `soak/interface.sh` | Soak da interface: abre o Sintonia Stream numa tela virtual (Xvfb) com | `limpar` · `memoria_mb` · `passo_api` |
| `soak/mediamtx.sh` | Sobe um servidor MediaMTX local para o soak transmitir de verdade (RTMP, |  |
| `soak/ws_ouvinte.py` | Cliente WebSocket da API que fica conectado durante o soak da interface. | `main` · `enviar` · `quadro` |
| `verificar.sh` | Mesmas verificações do CI: formatação, lint, testes e mapa do repositório. |  |
