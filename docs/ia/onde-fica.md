# Onde fica cada coisa

Mapa escrito à mão: da **tela** e de cada **recurso** até o código. Para achar um
texto, função ou arquivo específico use `python3 scripts/mapa/mapa.py --buscar <termo>`
(o índice gerado está em `mapa-do-repositorio.md`). Caminhos de UI abaixo são
relativos a `crates/sintonia-ui/src/`.

## Tela principal (de cima para baixo)

| Na tela | Arquivo e função | Lógica por trás |
|---|---|---|
| Montagem de tudo (ordem dos painéis, repintura, atalhos) | `app.rs` → `SintoniaApp::ui` | `Engine::snapshot` a cada quadro |
| Barra superior: marca, menus Arquivo/Configurações/Overlay/Exibir/Ajuda, AO VIVO/REC | `panels/menu_bar.rs` → `menu_bar`, `menus`, `on_air_indicators` | itens de menu: `menu.rs` (`MenuItem`, `menu_toggle`) |
| Monitores Preview e Output (cabeçalho com tally, imagem, medidor) | `panels/production.rs` → `production_area`, `monitor` | `widgets.rs` → `tally_header`, `paint_frame` |
| Barra de tempo do Preview/Output (decorrido / total / falta, linha do tempo com marcas, loop, Restart, play) | `panels/production.rs` → `media_bar` | `widgets.rs` → `timeline_bar`; `InputInfo::elapsed/play_length/remaining`; `Engine::seek/toggle_play/restart` |
| Áreas seguras e guia da vertical (ícone no título do Preview; EBU/SMPTE, 80/90%, grades, recorte 9:16, áreas das redes) | botão/menu: `panels/production.rs` → `safe_area_button`; desenho e menu: `safe_areas.rs` (`paint_guides`, `paint_vertical_guide`, `paint_social_zones`, `SintoniaApp::safe_area_menu`); cores: `theme::color::safe_action/safe_title/grid_line/vertical_guide/social_zone` | contas: `sintonia-core/src/safe_area.rs` (`SafeAreaMode`, `SafeAreaSettings` em `InterfaceSettings.safe_areas`, `VerticalMapping` igual ao `crop_area`/`band` do mixer, `SocialZone`) |
| Mark In / Mark Out (trecho que toca) | `panels/input_windows.rs` → `marks_editor` | `Engine::set_marks`; mídia: `file_input.rs` (`set_marks`, `seek_marked`, loop no `bus_loop`); preset: `PresetInput.mark_in/mark_out` |
| Coluna de transições (modelo do vMix): Quick Play, Cut, 1–4 com seta ▾ (efeito e duração), FTB, OVERLAY 1–4, T-bar | `panels/production.rs` → `transition_panel`, `transition_row`, `overlay_buttons` (`Engine::overlay_out` / `overlay_toggle_input`) | `Engine::quick_play`, `Engine::transition_slot`; mixer: `sintonia-mixer/src/mixer.rs` (`transition`, `cut`, `set_tbar`, `toggle_fade_to_black`); efeitos em `sintonia-mixer/src/compose.rs` |
| Caixas das entradas (número, nome, miniatura, 2 fileiras de botões) | `panels/inputs.rs` → `inputs_area`, `input_box`, `action_row` (Fechar/Quick Play/Cut/Loop), `layer_row` (1–4/Áudio/monitor/engrenagem), `tile_button` | `Engine::inputs`, `Engine::input_thumbnail` |
| Botões 1–4 da entrada (overlay: clique = Output, botão direito = só Preview) | `panels/inputs.rs` → `layer_row` | `Engine::overlay_toggle_input`, `Engine::overlay_preview_toggle`; mixer: `overlay_toggle`, `overlay_preview_toggle`, efeitos em `compose::overlay_effect` |
| Categorias das entradas (Todas, 6 cores, busca; arrastar a miniatura até a cor; renomear) | `panels/categories.rs` → `category_strip`, `input_search_row`, `InputFilter`; menu: `panels/inputs.rs` → `category_menu`; propriedades: `panels/input_windows.rs` → `category_picker`; cores: `theme::color::category` | `Engine::set_input_category`, `Engine::categories`; nomes: `sintonia-core/src/category.rs` (`CategorySettings`); preset: `PresetInput.category`, `PresetProject.categories` |
| Propriedades da entrada (engrenagem): abas Geral e Áudio, Mark In/Out (Ver entrada/Ver saída) e janela de monitor da entrada | `panels/input_windows.rs` → `input_props_window` (títulos: janela pequena; o resto: a grande de `input_look.rs`), `general_tab`, `audio_tab` (ganho, canais, áudio de outra entrada → `props_switch`), `marks_editor`, `input_monitor_windows` | `Engine::input_frame` (quadro cheio do monitor); `Engine::set_audio_gain_db`/`set_channel_mode`; `AudioControls::prepare` e `ChannelMode` em `sintonia-core/src/audio.rs` (aplicado em `AudioMixState::mix`, antes do MultiCorder); preset: `PresetInput.gain_db`/`channels` |
| Configurações da entrada: janela grande (Input Settings do vMix), abas Cor, Chroma key, Posição | `panels/input_look.rs` → `input_settings_window` (3 colunas de tamanho fixo; Expandir), `PropsTab`, `settings_side` (abas, Copiar de/Restaurar tudo), `look_stage` (prévia no xadrez, conta-gotas, arrastar/zoom), `audio_stage` (medidor grande de entrada só de som), `settings_panel`, `key_tab`, `colour_tab`, `position_tab` | tipos `sintonia-core/src/look.rs` (`InputLook`); desenho `sintonia-mixer/src/look.rs` (`apply`, `LookControl`, `auto_key_color`); aplicado nos appsinks de `sintonia-media/src/branch.rs`; `Engine::set_input_look`/`input_look`/`input_sample_color`/`input_auto_key_color`; preset: `PresetInput.look` (`[imagem]`) |
| Menu do botão direito na entrada (Preview, Cut, loop, áudio, renomear, fechar) | `panels/inputs.rs` → `input_context_menu`, `audio_source_menu` | `Engine::set_audio_source`, `Engine::rename_input` |
| Renomear entrada (duplo clique no nome) | `dialogs/mod.rs` → `rename_dialog` | `Engine::rename_input` |
| Mixer de áudio (Master + canais, minimizado) | `panels/audio_mixer.rs` → `audio_mixer`, `master_strip`, `audio_mixer_collapsed` | mistura: `sintonia-mixer/src/mixer.rs` (`AudioMixState::mix`) |
| Barra inferior (modelo do vMix): Adicionar Entrada, ⚙ + Gravar, ⚙ + Transmitir, em breve | `panels/bottom_bar.rs` → `bottom_bar`, `record_button`, `stream_button` | `Engine::toggle_recording`, `Engine::toggle_streaming` |
| Ícones da direita: Overlay, mixer, multiview, foto do Output, cadeado | `panels/bottom_bar.rs` → `bottom_icons`, `take_photo` | cadeado: `SintoniaApp::locked` (desliga produção, entradas e atalhos); Overlay abre a janela Camadas de overlay |
| Externa: NDI e SDI/HDMI (botão e engrenagem) | `panels/bottom_bar.rs` → `external_button`; janela `dialogs/external.rs` | `Engine::start_external`/`stop_external`, mensagens em `external_error`; pipelines `OutputTarget::Ndi`/`DeckLink` em `sintonia-output/src/pipeline.rs` (`start_raw`); formato SDI: `sdi_mode_for`/`sdi_mode_geometry` (`sintonia-core/src/settings.rs`) |
| MultiCorder (botão e engrenagem) | `panels/bottom_bar.rs` → `multicorder_button`; janela `dialogs/multicorder.rs` | `Engine::start_multicorder`/`stop_multicorder`; mixer: `Mixer::add_input_sink` (quadro e áudio crus da entrada); config: `MultiCorderSettings` |
| Presets (menu Presets → Nova produção / Abrir / Recentes / Salvar / Salvar como; Ctrl+S, Ctrl+Shift+S, Ctrl+Shift+O; nome no alto) | `presets.rs` → `preset_menu`, `preset_frame` (confirmação, progresso, avisos); atalhos em `shortcuts.rs`; nome no alto: `panels/menu_bar.rs` → `preset_chip` | formato: `sintonia-core/src/preset.rs` (`Preset`, TOML `.sintonia`); salvar/abrir: `sintonia-engine/src/engine/preset.rs` (`Engine::preset`, `request_save_preset`, `request_open_preset`, `open_preset`); `--preset` em `apps/sintonia-stream/src/main.rs` |
| Play/pausa automáticos e animação de títulos nas camadas de overlay | `Inner::handle_event` em `sintonia-engine/src/engine.rs` (`MixerEvent::OverlayStarted` / `OverlayEnded`, emitidos em `sintonia-mixer/src/mixer.rs`) | título em duas camadas: `Inner::title_shown_elsewhere`, `overlay_out`, proteção em `overlay_tick` |
| Automação (menu Automação, janela de regras, indicador AUTO) | `automation.rs` → `automation_window`, `automation_indicator`; menu em `panels/menu_bar.rs` | tipos e contas de horário/fuso: `sintonia-core/src/automation.rs` (`Trigger`, `Action`, `TimeTrigger::next_after`); vigia e execução: `sintonia-engine/src/engine/automation.rs` (`automation_tick`, `automation_event`, `run_action`), chamados na thread `sintonia-automation`; "Gravação terminou": `Inner::finish_recordings` (engine.rs) avisa `FinishedRecordings` quando todos os arquivos fecham (`OutputPipeline::output_files`, partes incluídas); "Copiar os arquivos": `copy_files` |
| Arrastar entrada para outra posição; recolher caixa (botão direito no título) | `panels/inputs.rs` → `drop_target`, `drag_ghost`, `collapsed_box` | `Engine::move_input`, `Engine::set_input_collapsed` |
| Barra de baixo: botão "Mais" (o que não coube), Transmitir dividido (`split_button` em `widgets.rs`), Composer/Overlay/foto/cadeado. Mixer e MultiView ficam só no menu Exibir | `panels/bottom_bar.rs` → `more_button`, `stream_button`, `bottom_icons`; menu: `panels/menu_bar.rs` | — |
| Entrada "Tela do computador" | `dialogs/add_input.rs` (`AddTab::Tela`) | `sintonia-media/src/capture.rs` → `screen_source` (d3d11screencapturesrc / avfvideosrc / ximagesrc) |
| Entrada "Navegador" (página da web: aba no Adicionar Entrada) | `dialogs/add_input.rs` (`AddTab::Navegador`, `browser_tab`) | `Engine::prepare_capture` (`VideoChoice::Browser`), `browser_label`; mídia: `sintonia-media/src/browser.rs` (abre/vigia/reabre o auxiliar, `appsrc` de vídeo e som, silêncio quando a página não tem som, perfis `perfil-N`); protocolo: `sintonia-core/src/navegador.rs`; ADR 0005 |
| Janela "Interagir…" da entrada Navegador (clicar, digitar, endereço, voltar/avançar) | `browser.rs` (`BrowserWindow`, `browser_toolbar`, `browser_view`, `browser_status`); abre por `panels/inputs.rs` (menu) e `panels/input_windows.rs` (`general_tab`) | `Engine::browser_command`, `Engine::browser_state` |
| Auxiliar do navegador (Chromium/CEF fora da tela; único `unsafe`) | — | `apps/sintonia-navegador/src/main.rs` (workspace à parte); pacote: `scripts/package/navegador.py`; CI: `.github/workflows/navegador.yml`; `.deb`: `packaging/linux/deb-com-navegador.sh` |
| PlayList (botão e janela; várias listas com nome) | `panels/bottom_bar.rs` → `playlist_button`; janela `panels/playlist.rs` → `playlist_window`, barra das listas `playlist_lists_bar` | `sintonia-engine/src/playlist.rs` (`Playlist`, `PlaylistState`: escolhida × tocando); `Engine::playlist_start/next/prev/stop`, `playlist_select/add/rename/duplicate/remove`, `playlist_start_named`; avanço em `playlist_tick` |
| Tela cheia (Output/Preview/MultiView/entrada em outro monitor) e MultiView | `screens.rs` → `screen_windows`, `paint_multiview`; botão: `panels/menu_bar.rs` → `fullscreen_button`; grade: `bottom_icons` | janelas nativas do egui (`show_viewport_immediate`, `with_monitor`) |
| Linha de status (formato, FPS, render, CPU, perdidos, loudness) | `panels/bottom_bar.rs` → `status_bar` | CPU: `CpuSampler` em `sintonia-engine/src/engine.rs` |
| Menu de destinos do Transmitir (seta ▴) | `panels/bottom_bar.rs` → `destinations_menu` | `Engine::toggle_stream_destination` |
| Avisos no canto (toasts) | `toasts.rs` | — |
| Atalhos de teclado (1–9, Espaço, Enter, F, P, Ctrl+O, Ctrl+, F11) | `shortcuts.rs` → `handle_shortcuts` | — |

## Janelas

| Janela | Arquivo | Observação |
|---|---|---|
| Adicionar Entrada (Arquivo, Câmera, Blackmagic, NDI, Stream / URL, Microfone, Tela, Navegador, Título, Gerador) | `dialogs/add_input.rs` (`stream_tab`, `ndi_manual`) | abre em segundo plano: `Engine::request_capture_input`; Atualizar: `Engine::refresh_devices` |
| Transmissão (5 destinos) | `dialogs/stream.rs` | destinos: `sintonia-core/src/settings.rs` (`StreamDestination`, `STREAM_DESTINATIONS`) |
| Saída vertical 9:16 (monitor ao lado do Output, página Configurações → Saída vertical, formato do destino, etiqueta 16:9/9:16, Tela cheia → Vertical) | monitor: `panels/production.rs` → `vertical_monitor`; página: `dialogs/vertical.rs` (`VerticalPanel`, prévia ao vivo com `Engine::try_vertical`) dentro de `dialogs/settings.rs` (`SettingsPage::Vertical`); formato: `dialogs/stream.rs` → `form`; etiqueta: `bottom_bar.rs` → `destinations_menu`; tela cheia: `screens.rs` (`ScreenSource::Vertical`) | tipos: `sintonia-core/src/vertical.rs` (`VerticalSettings`, `VerticalModel`, `StreamFormat`, `vertical_format`); desenho dos 4 modelos: `sintonia-mixer/src/vertical.rs` (`render`); barramento (thread `sintonia-vertical`, destinos 9:16, gravação "… vertical", prévia): `sintonia-engine/src/engine/vertical.rs` (`VerticalBus`, `apply_vertical`, `attach_vertical`); saídas ligam por `SinkRef` em `engine.rs` |
| Gravação (inclui "camadas de overlay na gravação" = gravação limpa) | `dialogs/recording.rs` | nome do arquivo: `RecordingSettings::render_file_name`; camadas: `RecordingSettings::overlay_mask` → `Mixer::add_sink_with_overlays` / `set_sink_overlays` |
| Configurações (Geral, Vídeo, Áudio, Transições, Saídas, Atalhos, Diagnóstico, Sobre) | `dialogs/settings.rs` | uma função `page_*` por página |
| Configurações → Controle remoto (API): ligar, porta, senha, TCP do vMix, situação e endereços | `dialogs/api.rs` (`ApiPanel`, `status_card`) dentro de `dialogs/settings.rs` (`SettingsPage::Api`) | rascunho vai para `Settings::api` ao salvar; situação: `app.api.status()` (`SintoniaApp.api`, criado em `apps/sintonia-stream/src/main.rs`) |
| Loudness do Master | `dialogs/loudness.rs` | medição: `sintonia-mixer/src/loudness.rs` |
| Só uma janela de edição por vez, Esc fecha | `dialogs/mod.rs` → `close_editing_dialogs`, `show_dialogs` | — |
| Escolher arquivos/pastas sem travar a tela | `picker.rs` (`Picker`) | o diálogo do sistema roda fora da thread da UI |
| Camada de overlay travada (só a automação põe/tira; a PlayList tira; operador e API recusados) | página: `dialogs/settings.rs` → `page_overlay` (`SettingsPage::Overlay`); botões apagados/meio foscos: `panels/inputs.rs` (`layer_row`, `Look::Faded`), `panels/production.rs` (coluna OVERLAY), `overlay/channels.rs` ("Travada"); editor de título: `overlay/editor.rs` (`locked_layer`) | `OverlayChannelConfig.locked` (`sintonia-core/src/overlay.rs`, vai no preset por `overlay_channels`), `OverlayLayerStatus.locked`; `Engine::overlay_locked`/`input_locked_layer`/`check_layer`, `Inner::overlay_out_everything` (automação e PlayList), `EngineError::LayerLocked`/`InputInLockedLayer`; automação: `overlay_in_auto` em `engine/automation.rs`; API: `travada` no estado (`sintonia-api/src/estado.rs`) |
| Camadas de overlay (efeito, duração, tempo no ar, o que está no ar) | `overlay/channels.rs` → `channels_window` | `OverlayChannelConfig` (`sintonia-core/src/overlay.rs`); tempo no ar: `overlay_tick` em `sintonia-engine/src/engine.rs` |
| Câmera: tamanho, fps e formato (Automático, Cru, MJPEG, H.264) ao adicionar e na aba Geral da entrada; "Recebendo: …" das entradas ao vivo | menus: `dialogs/camera_format.rs` → `picker`; Adicionar: `dialogs/add_input.rs` (`camera_setting`, `VideoChoice::Camera`); entrada: `panels/input_windows.rs` → `signal_section` | escolha/automático: `sintonia-core/src/camera.rs` (`CameraSetting`, `CameraMode`, `resolve`); modos das caps e caps pedidas: `sintonia-media/src/camera.rs` (`modes_from_caps`, `caps_for`, `describe_caps`); `capsfilter` e reabrir: `CaptureInput::set_camera_mode`/`signal` em `sintonia-media/src/capture.rs`; `Engine::camera_format`/`set_camera_format`/`input_signal`; preset: `PresetVideo::Dispositivo.captura` |
| Adicionar Entrada → Título | `dialogs/add_input.rs` → `title_tab`, `add_title` | `Engine::add_title_input` |
| Editor de título (texto, Ao vivo, campo ligado a fonte, ◀ ▶ linhas) | `overlay/editor.rs` → `title_editor_window`, `binding_combos` | `Engine::title_fields`, `set_title_text`, `set_title_binding`, `data_next_row` |
| Composer (modelos: camadas, tela com arrastar, inspetor) | `overlay/composer.rs` → `composer_window`, `composer_center`, `composer_inspector` | desenho da tela: `Engine::composer_render` → `StillRenderer`; botão na barra de baixo: `panels/bottom_bar.rs` → `bottom_icons` |
| Composer: Exportar…/Importar… modelo (arquivo `.sintonia-modelo` com as imagens dentro) | `overlay/composer.rs` → `composer_models`, `export_model`, `import_models`, `package_results`; janelas: `picker.rs` → `save_model`, `pick_model` | `sintonia-overlay/src/package.rs` (`export_models`, `import_models`; reexportado como `sintonia_engine::model_package`); pasta das imagens: `Settings::model_images_dir` |
| Composer: camada Entrada (vídeo ao vivo de outra entrada no modelo: câmeras lado a lado) | `overlay/composer.rs` → botão "+ Entrada" em `composer_center` (escolhe a próxima câmera e põe a 2ª à direita), `content_tab` (entrada, encaixe), `input_style` (forma, borda), `layer_input_choices` | tipos: `LayerKind::Input`, `VideoFit`, `OverlayLayer.{input, fit, border}` e `OverlayLayer::set_input` (o nome "Entrada N" acompanha a entrada escolhida) em `sintonia-core/src/overlay.rs`; desenho: `Renderer::input_layer`/`scale_frame` em `sintonia-overlay/src/render.rs`; vídeo pelo número: `sintonia-overlay/src/feeds.rs` (`InputFeeds`), publicado por `Inner::refresh_feeds` em `sintonia-engine/src/engine.rs`; prévia ao vivo no Composer: `still.rs` (`LIVE_EVERY`) |
| Composer: seleção múltipla, Vincular/Desvincular (= agrupar), "Vincular com…", duplicar, atalhos, Expandir | `overlay/composer.rs` → `ComposerState::pick`, `composer_apply` (`SelectionAction`, `LinkWith`), `composer_inspector` | regras puras: `OverlayModel::{group_layers, ungroup_layers, group_members, duplicate_layers, move_layers, remove_layers}` em `sintonia-core/src/overlay.rs` |
| Composer: tela (quadriculado, réguas, guias, ímã, seleção em área, arrastar) | `overlay/composer/canvas.rs` → `composer_canvas`, `snap`, `GuideDrag`; opções no rodapé de `composer_center` (`plain_bg`, `hide_rulers`, `no_snap`) | guias salvas no modelo: `OverlayModel.guides` (`Guide`) em `sintonia-core/src/overlay.rs`; cores: `theme::color::{composer_guide, snap_line, checker_dark, checker_light}` |
| Propriedades do título (a mesma janela grande das outras entradas: Geral com Editor de título e "Abrir o modelo no Composer", Áudio, prévia ao vivo) | `panels/input_look.rs` → `input_settings_window` (`title_input`: sem Cor/Key/Posição), `look_stage`; `panels/input_windows.rs` → `general_tab` | títulos não têm ajustes de imagem: `Source::set_look` em `sintonia-engine/src/source.rs` |
| Som do título (Sem som / das entradas do modelo / de uma entrada de som) | `panels/input_windows.rs` → `title_audio` (aba Áudio, via `audio_tab`) | `Engine::set_layers_audio` e `Inner::refresh_layer_audio` (chamada em `refresh_feeds`) em `sintonia-engine/src/engine.rs`; mixer: `Mixer::set_audio_carry` (`audio_carry`) em `sintonia-mixer/src/mixer.rs`; preset: `PresetInput.layers_audio` |
| Fontes de dados (CSV/Google Sheets, RSS, JSON; linha selecionada, avançar sozinho) | `overlay/sources.rs` → `sources_window`, `source_detail` | `sintonia-overlay/src/hub.rs` (`DataHub`), leitura em `data.rs` |

## Aparência

| O quê | Onde |
|---|---|
| Cores (temas escuro e claro), fontes, estilo dos widgets | `theme.rs` (`color::*`, `ESCURO`, `CLARO`, `aplicar`) |
| Ícones (todos vetoriais) | `icons.rs` (`Icon`, `kind_icon`) |
| Caixas de seleção, opções, texto que corta com "…", texto de largura fixa | `widgets.rs` (`checkbox`, `radio_value`, `fit_text`, `fixed_text`) |
| Itens de menu (ícone, texto, atalho) | `menu.rs` |
| Cartões, etiquetas (chips), selo de estado, miniatura com tally, barra de progresso, estado vazio | `kit.rs` (`card`, `paint_chip`, `status_pill`, `video_thumb`, `progress`, `empty_state`) |

## Recursos (fora da interface)

| Recurso | Onde |
|---|---|
| Fachada usada pela UI (tudo passa por aqui) | `crates/sintonia-engine/src/engine.rs` (`Engine`) |
| Entradas de arquivo (vídeo, imagem, áudio, loop, seek, Mark In/Out) | `crates/sintonia-media/src/file_input.rs` |
| Entradas ao vivo (câmera, Blackmagic, NDI, stream SRT/RTMP/RTSP/HLS/UDP, microfone, gerador; reconexão) | `crates/sintonia-media/src/capture.rs` (`LiveVideo`) |
| Validação de endereços de stream | `crates/sintonia-core/src/capture.rs` (`validate_stream_url`) |
| Lista de dispositivos (DeviceMonitor, duplicatas entre APIs) | `crates/sintonia-media/src/devices.rs` |
| Ramos comuns de vídeo/áudio das entradas (desentrelaçar, RGBA, ajustes da entrada, miniatura, áudio 48 kHz) | `crates/sintonia-media/src/branch.rs` |
| Arquivo ou ao vivo atrás de uma interface só | `crates/sintonia-engine/src/source.rs` (`Source`) |
| Câmera(s) usando o áudio de outra entrada (várias câmeras, um microfone, sem corte na troca) | `Engine::set_audio_source` → `Mixer::set_audio_link`; soma dos pesos em `plan_frame` (`audio_links`) e mistura em `AudioMixState::mix` (`sintonia-mixer/src/mixer.rs`); botão **Áudio N** na caixa: `panels/inputs.rs` |
| Preview/Program, transições, FTB, mix de áudio | `crates/sintonia-mixer/src/mixer.rs` |
| Camadas de overlay 1–4 (Output e só Preview, efeito por camada) | `crates/sintonia-mixer/src/mixer.rs` (`OverlayChannel`, `overlay_in/out/toggle`) |
| Títulos como entradas (modelo + textos + fontes, animação ao entrar/sair) | `crates/sintonia-engine/src/overlays.rs` (`TitleEntry`); desenho: `crates/sintonia-overlay/src/title.rs` (`TitleInput`) |
| Desenho dos modelos (texto, caixa, imagem, relógio, letreiro, animações) | `crates/sintonia-overlay/src/render.rs` (`Renderer`) |
| Modelos, campos `{nome}`, fontes e camadas salvos | `crates/sintonia-core/src/overlay.rs` (`OverlaySettings`) |
| Loudness (BS.1770, normalização, limitador) | `crates/sintonia-mixer/src/loudness.rs`; padrões em `sintonia-core/src/loudness.rs` |
| Transmissão RTMP/SRT e gravação (encoders, mux, reconexão) | `crates/sintonia-output/src/pipeline.rs`, `encoder.rs`; supervisão em `Engine::supervise` |
| Ouvir no computador (fones/caixas) | `crates/sintonia-output/src/monitor.rs` |
| Configurações salvas (`settings.toml`) | `crates/sintonia-core/src/settings.rs` |
| API de controle remoto (guia: `docs/API.md`; decisão: `docs/adr/0004-api-controle-remoto.md`) | `crates/sintonia-api/src/`: comandos em português `comando.rs` (`Comando`, `COMANDOS`, `executar`); estado JSON `estado.rs` (`Estado`); HTTP e rotas `http.rs` (`rotear`, senha em `autorizado`); WebSocket `ws.rs`; supervisor e conexões `servidor.rs` (`ApiServer`, `ApiStatus`); vMix (só traduz) `vmix/`: funções `funcoes.rs`, XML/tally/XMLTEXT `xml.rs`, TCP 8099 `tcp.rs`; configurações `sintonia-core/src/api.rs` (`ApiSettings`) |
| Linha de comando e janela | `apps/sintonia-stream/src/main.rs` |

## Build, testes e pacotes

| O quê | Onde |
|---|---|
| Checagem completa (fmt, clippy, testes, mapa) | `scripts/verificar.sh` |
| `.zip` portátil do Windows (a partir do Linux) | `scripts/build-windows.sh`; plugins incluídos em `scripts/package/gstreamer_portatil.py` |
| CI e releases | `.github/workflows/` (`ci.yml`, `release.yml`, `version.yml`) |
| Soak (teste longo de tudo; recurso novo = etapa nova) | engine: `crates/sintonia-engine/tests/soak.rs` (`ETAPAS`, saúde por rodada, vigia de travamento); tela: `scripts/soak/interface.sh` (`PASSOS`, inclusive os de API: `api`, `web`, `vmix`; cliente WebSocket `scripts/soak/ws_ouvinte.py`); workflow: `.github/workflows/soak.yml` |
| Testes da API com servidor de verdade (senha, comandos, vMix web/TCP, WebSocket, troca de porta) | `crates/sintonia-api/tests/api.rs` |
| Soak das saídas no MediaMTX (RTMP, SRT, vertical, retorno RTMP/RTSP, reconexão) | `crates/sintonia-engine/tests/soak.rs` → `transmissao_mediamtx`, `MediaMtx` (API na porta 9997); servidor: `scripts/soak/mediamtx.sh`; versão: `MEDIAMTX_VERSION` em `.github/workflows/soak.yml` |
| Mídia sintética para testes | `crates/sintonia-media/src/testing.rs` |
| Logs em arquivo, relatório de travamento, aviso "fechou sem querer" | `apps/sintonia-stream/src/main.rs` (`init_logging`, `install_crash_report`, `mark_running`); aviso: `dialogs/mod.rs` → `crash_notice_dialog`; menu Ajuda → Abrir pasta de logs em `panels/menu_bar.rs` | pasta: `Settings::logs_dir` (core); avisos do GStreamer no log: `sintonia-media/src/lib.rs` → `forward_gstreamer_log` |
