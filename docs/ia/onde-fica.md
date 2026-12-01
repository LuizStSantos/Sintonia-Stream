# Onde fica cada coisa

Mapa escrito à mão: da **tela** e de cada **recurso** até o código. Para achar um
texto, função ou arquivo específico use `python3 scripts/mapa/mapa.py --buscar <termo>`
(o índice gerado está em `mapa-do-repositorio.md`). Caminhos de UI abaixo são
relativos a `crates/sintonia-ui/src/`.

## Tela principal (de cima para baixo)

| Na tela | Arquivo e função | Lógica por trás |
|---|---|---|
| Montagem de tudo (ordem dos painéis, repintura, atalhos) | `app.rs` → `SintoniaApp::ui` | `Engine::snapshot` a cada quadro |
| Barra superior: marca, menus Arquivo/Configurações/Exibir/Ajuda, AO VIVO/REC | `panels/menu_bar.rs` → `menu_bar`, `menus`, `on_air_indicators` | itens de menu: `menu.rs` (`MenuItem`, `menu_toggle`) |
| Monitores Preview e Output (cabeçalho com tally, imagem, medidor) | `panels/production.rs` → `production_area`, `monitor` | `widgets.rs` → `tally_header`, `paint_frame` |
| Barra de mídia (voltar, play, loop, progresso, tempo) | `panels/production.rs` → `media_bar` | `widgets.rs` → `seek_bar`, `time_label`; `Engine::seek/toggle_play` |
| Coluna de transições (modelo do vMix): Quick Play, Cut, 1–4 com seta ▾ (efeito e duração), FTB, T-bar | `panels/production.rs` → `transition_panel`, `transition_row` | `Engine::quick_play`, `Engine::transition_slot`; mixer: `sintonia-mixer/src/mixer.rs` (`transition`, `cut`, `set_tbar`, `toggle_fade_to_black`); efeitos em `sintonia-mixer/src/compose.rs` |
| Caixas das entradas (número, nome, miniatura, botões) | `panels/inputs.rs` → `inputs_area`, `input_box`, `thumb_overlays` | `Engine::inputs`, `Engine::input_thumbnail` |
| Menu do botão direito na entrada (Preview, Cut, loop, áudio, renomear, fechar) | `panels/inputs.rs` → `input_context_menu`, `audio_source_menu` | `Engine::set_audio_source`, `Engine::rename_input` |
| Renomear entrada (duplo clique no nome) | `dialogs/mod.rs` → `rename_dialog` | `Engine::rename_input` |
| Mixer de áudio (Master + canais, minimizado) | `panels/audio_mixer.rs` → `audio_mixer`, `master_strip`, `audio_mixer_collapsed` | mistura: `sintonia-mixer/src/mixer.rs` (`AudioMixState::mix`) |
| Barra inferior (modelo do vMix): Adicionar Entrada, ⚙ + Gravar, ⚙ + Transmitir, em breve | `panels/bottom_bar.rs` → `bottom_bar`, `record_button`, `stream_button` | `Engine::toggle_recording`, `Engine::toggle_streaming` |
| Ícones da direita: Overlay, mixer, multiview, foto do Output, cadeado | `panels/bottom_bar.rs` → `bottom_icons`, `take_photo` | cadeado: `SintoniaApp::locked` (desliga produção, entradas e atalhos) |
| Linha de status (formato, FPS, render, CPU, perdidos, loudness) | `panels/bottom_bar.rs` → `status_bar` | CPU: `CpuSampler` em `sintonia-engine/src/engine.rs` |
| Menu de destinos do Transmitir (seta ▴) | `panels/bottom_bar.rs` → `destinations_menu` | `Engine::toggle_stream_destination` |
| Avisos no canto (toasts) | `toasts.rs` | — |
| Atalhos de teclado (1–9, Espaço, Enter, F, P, Ctrl+O, Ctrl+, F11) | `shortcuts.rs` → `handle_shortcuts` | — |

## Janelas

| Janela | Arquivo | Observação |
|---|---|---|
| Adicionar Entrada (Arquivo, Câmera, Blackmagic, NDI, Stream / URL, Microfone, Gerador) | `dialogs/add_input.rs` (`stream_tab`, `ndi_manual`) | abre em segundo plano: `Engine::request_capture_input`; Atualizar: `Engine::refresh_devices` |
| Transmissão (5 destinos) | `dialogs/stream.rs` | destinos: `sintonia-core/src/settings.rs` (`StreamDestination`, `STREAM_DESTINATIONS`) |
| Gravação | `dialogs/recording.rs` | nome do arquivo: `RecordingSettings::render_file_name` |
| Configurações (Geral, Vídeo, Áudio, Transições, Saídas, Atalhos, Diagnóstico, Sobre) | `dialogs/settings.rs` | uma função `page_*` por página |
| Loudness do Master | `dialogs/loudness.rs` | medição: `sintonia-mixer/src/loudness.rs` |
| Só uma janela de edição por vez, Esc fecha | `dialogs/mod.rs` → `close_editing_dialogs`, `show_dialogs` | — |
| Escolher arquivos/pastas sem travar a tela | `picker.rs` (`Picker`) | o diálogo do sistema roda fora da thread da UI |

## Aparência

| O quê | Onde |
|---|---|
| Cores (temas escuro e claro), fontes, estilo dos widgets | `theme.rs` (`color::*`, `ESCURO`, `CLARO`, `aplicar`) |
| Ícones (todos vetoriais) | `icons.rs` (`Icon`, `kind_icon`) |
| Caixas de seleção, opções, texto que corta com "…", texto de largura fixa | `widgets.rs` (`checkbox`, `radio_value`, `fit_text`, `fixed_text`) |
| Itens de menu (ícone, texto, atalho) | `menu.rs` |

## Recursos (fora da interface)

| Recurso | Onde |
|---|---|
| Fachada usada pela UI (tudo passa por aqui) | `crates/sintonia-engine/src/engine.rs` (`Engine`) |
| Entradas de arquivo (vídeo, imagem, áudio, loop, seek) | `crates/sintonia-media/src/file_input.rs` |
| Entradas ao vivo (câmera, Blackmagic, NDI, stream SRT/RTMP/RTSP/HLS/UDP, microfone, gerador; reconexão) | `crates/sintonia-media/src/capture.rs` (`LiveVideo`) |
| Validação de endereços de stream | `crates/sintonia-core/src/capture.rs` (`validate_stream_url`) |
| Lista de dispositivos (DeviceMonitor, duplicatas entre APIs) | `crates/sintonia-media/src/devices.rs` |
| Ramos comuns de vídeo/áudio das entradas (RGBA, miniatura, áudio 48 kHz) | `crates/sintonia-media/src/branch.rs` |
| Arquivo ou ao vivo atrás de uma interface só | `crates/sintonia-engine/src/source.rs` (`Source`) |
| Câmera usando o áudio de outra entrada | `Engine::set_audio_source` + `AudioControls::routed` (`sintonia-core/src/audio.rs`) |
| Preview/Program, transições, FTB, mix de áudio | `crates/sintonia-mixer/src/mixer.rs` |
| Loudness (BS.1770, normalização, limitador) | `crates/sintonia-mixer/src/loudness.rs`; padrões em `sintonia-core/src/loudness.rs` |
| Transmissão RTMP/SRT e gravação (encoders, mux, reconexão) | `crates/sintonia-output/src/pipeline.rs`, `encoder.rs`; supervisão em `Engine::supervise` |
| Ouvir no computador (fones/caixas) | `crates/sintonia-output/src/monitor.rs` |
| Configurações salvas (`settings.toml`) | `crates/sintonia-core/src/settings.rs` |
| Linha de comando e janela | `apps/sintonia-stream/src/main.rs` |

## Build, testes e pacotes

| O quê | Onde |
|---|---|
| Checagem completa (fmt, clippy, testes, mapa) | `scripts/verificar.sh` |
| `.zip` portátil do Windows (a partir do Linux) | `scripts/build-windows.sh`; plugins incluídos em `scripts/package/gstreamer_portatil.py` |
| CI e releases | `.github/workflows/` (`ci.yml`, `release.yml`, `version.yml`) |
| Mídia sintética para testes | `crates/sintonia-media/src/testing.rs` |
