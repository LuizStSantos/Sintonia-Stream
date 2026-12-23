//! Aplicativo egui: estado da interface e montagem do layout.

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Frame, Margin, RichText};
use sintonia_engine::core::InputId;
use sintonia_engine::{Engine, EngineSnapshot};

use crate::dialogs::Dialogs;
use crate::textures::TextureCache;
use crate::theme::{self, color};
use crate::toasts::Toasts;

/// Estado da interface.
pub struct SintoniaApp {
    /// Avisar (até o operador fechar) que a última execução não fechou normalmente.
    pub(crate) crash_notice: bool,
    /// Primeira vez: a pergunta do formato do projeto aberta, com a escolha.
    pub(crate) first_run: Option<sintonia_engine::core::VideoFormat>,
    /// O formato mudou em Configurações: perguntar se reabre agora.
    pub(crate) reopen_prompt: bool,
    /// Ligado = o programa reabre depois de fechar (ver `StartInfo::relaunch`).
    pub(crate) relaunch: Arc<std::sync::atomic::AtomicBool>,
    /// Avisa o programa que a janela fechou (vigia do fechamento).
    on_exit: Option<fn()>,
    /// Pasta dos logs (Ajuda → Abrir pasta de logs).
    pub(crate) logs_dir: Option<std::path::PathBuf>,
    pub(crate) engine: Arc<Engine>,
    /// API de controle remoto (a página Configurações → API mostra a situação).
    pub(crate) api: Arc<sintonia_api::ApiServer>,
    pub(crate) snapshot: EngineSnapshot,
    pub(crate) textures: TextureCache,
    /// Preview e Output direto da placa (a janela na placa do mixer).
    pub(crate) gpu_monitors: Option<crate::gpu_screen::GpuMonitors>,
    pub(crate) toasts: Toasts,
    pub(crate) dialogs: Dialogs,
    /// Valor exibido na T-bar (0..1).
    pub(crate) tbar: f32,
    pub(crate) show_audio_mixer: bool,
    /// Áreas seguras e guia da vertical (cópia das configurações da interface).
    pub(crate) safe_areas: sintonia_engine::core::safe_area::SafeAreaSettings,
    /// Mixer de áudio minimizado (só o master).
    pub(crate) mixer_collapsed: bool,
    pub(crate) light_theme: bool,
    /// Altura do Preview/Output escolhida na divisória (fração da área entre o
    /// menu e a barra de baixo); `None` = automática.
    pub(crate) production_share: Option<f32>,
    /// A divisória está sendo arrastada (salva só ao soltar).
    pub(crate) splitter_dragging: bool,
    /// Largura do mixer de áudio escolhida na divisória (pixels); `None` = padrão.
    pub(crate) mixer_width: Option<f32>,
    /// Arrastando a divisória do mixer (salva só ao soltar).
    pub(crate) mixer_dragging: bool,
    /// Largura dos menus da barra de cima (medida no quadro anterior), para
    /// compactar o canto direito em telas estreitas (monitor em pé).
    pub(crate) menus_width: f32,
    /// Ícone do Sintonia carregado como textura (marca no topo).
    pub(crate) brand: Option<egui::TextureHandle>,
    /// Pedido de fechar com transmissão/gravação ativa aguardando confirmação.
    pub(crate) confirm_close: bool,
    /// Fechamento já confirmado pelo operador.
    pub(crate) close_confirmed: bool,
    /// Aviso de disco baixo já exibido nesta gravação.
    pub(crate) disk_warned: bool,
    /// A vertical está mandando a prévia no tamanho inteiro (tela cheia).
    vertical_full: bool,
    /// Contexto do egui (para pedir repintura de outras threads).
    pub(crate) egui_ctx: egui::Context,
    /// Janela de escolha de arquivos aberta fora da thread da interface.
    pub(crate) picker: crate::picker::Picker,
    /// Filtro da área de entradas (categoria e busca).
    pub(crate) input_filter: crate::panels::categories::InputFilter,
    /// Entrada sendo renomeada: (id, texto em edição).
    pub(crate) renaming: Option<(sintonia_engine::core::InputId, String)>,
    /// Controles travados (cadeado da barra inferior).
    pub(crate) locked: bool,
    /// Foto do Output sendo salva em segundo plano.
    pub(crate) photo_rx: Option<std::sync::mpsc::Receiver<Result<PathBuf, String>>>,
    /// Entradas com janela de monitor aberta.
    pub(crate) input_monitors: Vec<InputId>,
    /// Janela Interagir da entrada Navegador aberta.
    pub(crate) browser_window: Option<crate::browser::BrowserWindow>,
    /// Propriedades da entrada abertas (id, nome em edição).
    pub(crate) input_props: Option<(InputId, String)>,
    /// Aba aberta na janela de propriedades da entrada.
    pub(crate) input_props_tab: crate::panels::input_look::PropsTab,
    /// Conta-gotas do chroma key ligado (clique na prévia pega a cor).
    pub(crate) look_eyedropper: bool,
    /// Janela de propriedades da entrada ocupando a tela toda.
    pub(crate) input_props_expanded: bool,
    /// Pedido de abrir as propriedades de outra entrada (ex.: "Abrir a
    /// entrada 3", que dá o som desta).
    pub(crate) props_switch: Option<InputId>,
    /// Painel Overlay, Composer e Fontes de dados.
    pub(crate) overlay: crate::overlay::OverlayUi,
    /// Janela PlayList: aberta, item escolhido na lista e entrada escolhida à esquerda.
    pub(crate) playlist_open: bool,
    pub(crate) playlist_sel: Option<usize>,
    pub(crate) playlist_pick: Option<InputId>,
    pub(crate) playlist_from_selected: bool,
    /// Nome em edição da PlayList escolhida (Renomear) e confirmação de excluir.
    pub(crate) playlist_rename: Option<String>,
    pub(crate) playlist_confirm_delete: bool,
    /// Telas extras (tela cheia e MultiView).
    pub(crate) screens: crate::screens::Screens,
    /// Presets: janelas de arquivo, confirmação e avisos.
    pub(crate) presets: crate::presets::PresetUi,
    /// Janela Automação (regras "quando X, faça Y").
    pub(crate) automation: crate::automation::AutomationUi,
}

impl std::fmt::Debug for SintoniaApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SintoniaApp").finish_non_exhaustive()
    }
}

impl SintoniaApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        engine: Arc<Engine>,
        api: Arc<sintonia_api::ApiServer>,
        start: crate::StartInfo,
    ) -> Self {
        let interface = engine.settings().interface;
        cc.egui_ctx.set_fonts(theme::fontes());
        theme::aplicar(&cc.egui_ctx, interface.light_theme);
        let snapshot = engine.snapshot();
        let toasts = Toasts::default();
        Self {
            crash_notice: start.closed_unexpectedly,
            first_run: start.first_run.then(|| engine.format()),
            reopen_prompt: false,
            relaunch: start.relaunch,
            logs_dir: start.logs_dir,
            on_exit: start.on_exit,
            egui_ctx: cc.egui_ctx.clone(),
            picker: crate::picker::Picker::default(),
            renaming: None,
            input_filter: Default::default(),
            locked: false,
            photo_rx: None,
            input_monitors: Vec::new(),
            browser_window: None,
            input_props: None,
            input_props_tab: Default::default(),
            look_eyedropper: false,
            input_props_expanded: false,
            props_switch: None,
            overlay: crate::overlay::OverlayUi::default(),
            playlist_open: false,
            playlist_sel: None,
            playlist_pick: None,
            playlist_from_selected: false,
            playlist_rename: None,
            playlist_confirm_delete: false,
            screens: crate::screens::Screens::new(&interface.fullscreen),
            presets: crate::presets::PresetUi::default(),
            automation: crate::automation::AutomationUi::default(),
            brand: theme::textura_marca(&cc.egui_ctx),
            engine,
            api,
            snapshot,
            textures: TextureCache::default(),
            gpu_monitors: crate::gpu_screen::GpuMonitors::new(cc),
            toasts,
            dialogs: Dialogs::default(),
            tbar: 0.0,
            show_audio_mixer: interface.show_audio_mixer,
            safe_areas: interface.safe_areas,
            mixer_collapsed: interface.audio_mixer_collapsed,
            light_theme: interface.light_theme,
            production_share: interface
                .production_share
                .map(|permille| f32::from(permille) / 1000.0),
            splitter_dragging: false,
            mixer_width: interface.audio_mixer_width.map(f32::from),
            mixer_dragging: false,
            menus_width: 450.0,
            confirm_close: false,
            close_confirmed: false,
            disk_warned: false,
            vertical_full: false,
        }
    }

    /// Salva as preferências de interface quando mudam.
    pub(crate) fn save_interface(&mut self, ctx: &egui::Context) {
        if self.light_theme != theme::tema_claro() {
            theme::aplicar(ctx, self.light_theme);
        }
        let (light, mixer, collapsed) = (
            self.light_theme,
            self.show_audio_mixer,
            self.mixer_collapsed,
        );
        let current = self.engine.settings().interface;
        // A divisória salva ao soltar (não a cada quadro do arrasto).
        let share = if self.splitter_dragging {
            current.production_share
        } else {
            self.production_share
                .map(|share| (share * 1000.0).round().clamp(1.0, 1000.0) as u16)
        };
        let mixer_width = if self.mixer_dragging {
            current.audio_mixer_width
        } else {
            self.mixer_width
                .map(|w| w.round().clamp(1.0, 4000.0) as u16)
        };
        if (current.light_theme != light
            || current.show_audio_mixer != mixer
            || current.audio_mixer_collapsed != collapsed
            || current.production_share != share
            || current.audio_mixer_width != mixer_width)
            && let Err(e) = self.engine.update_settings(|s| {
                s.interface.light_theme = light;
                s.interface.show_audio_mixer = mixer;
                s.interface.audio_mixer_collapsed = collapsed;
                s.interface.production_share = share;
                s.interface.audio_mixer_width = mixer_width;
            })
        {
            self.toasts
                .error(format!("Falha ao salvar preferências: {e}"));
        }
    }

    /// Nome amigável de uma entrada ("2 - Abertura").
    pub(crate) fn input_label(&self, id: Option<InputId>) -> String {
        id.and_then(|id| self.snapshot.inputs.iter().find(|i| i.id == id))
            .map(|i| format!("{} - {}", i.number, i.title))
            .unwrap_or_default()
    }

    /// Adiciona arquivos como entradas, reportando erros.
    pub(crate) fn add_files(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            match self.engine.add_file_input(&path) {
                Ok(_) => self.toasts.info(format!(
                    "Entrada adicionada: {}",
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                )),
                Err(e) => self.toasts.error(format!("Não foi possível abrir: {e}")),
            }
        }
    }

    /// Abre o seletor de arquivos do sistema (sem travar o Preview/Output).
    pub(crate) fn pick_files(&mut self) {
        let ctx = self.egui_ctx.clone();
        self.picker.pick_media_files(&ctx);
    }

    /// Arquivos escolhidos na janela do sistema (quando ela fecha).
    fn collect_picked_files(&mut self) {
        if let Some(files) = self.picker.take()
            && !files.is_empty()
        {
            self.add_files(files);
        }
    }

    /// Entradas ao vivo abertas em segundo plano: entram na lista e avisam.
    fn collect_capture_results(&mut self) {
        for (title, result) in self.engine.take_capture_results() {
            match result {
                Ok(_) => self.toasts.info(format!("{title} adicionada")),
                Err(e) => self.toasts.error(format!("{title}: {e}")),
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        });
        if !dropped.is_empty() {
            self.add_files(dropped);
        }
    }

    fn refresh_textures(&mut self, ctx: &egui::Context) {
        // Janela na placa do mixer: o Preview e o Output já estão lá. Só pede
        // o quadro da memória (e o mixer só o lê de volta) quando não estão.
        let (gpu_preview, gpu_program) = match &mut self.gpu_monitors {
            Some(gpu) => gpu.frame(&self.engine),
            None => (None, None),
        };
        if gpu_preview.is_none() {
            self.textures
                .update_preview(ctx, self.engine.preview_frame());
        }
        if gpu_program.is_none() {
            self.textures
                .update_program(ctx, self.engine.program_frame());
        }
        self.textures.set_gpu(gpu_preview, gpu_program);
        let ids: Vec<InputId> = self.snapshot.inputs.iter().map(|i| i.id).collect();
        for id in &ids {
            self.textures
                .update_thumb(ctx, *id, self.engine.input_thumbnail(*id));
        }
        self.textures.retain_thumbs(&ids);
        let mut full: Vec<InputId> = self.input_monitors.clone();
        full.extend(self.screens.full_inputs());
        // Prévia grande das propriedades da entrada.
        if let Some((id, _)) = &self.input_props {
            full.push(*id);
        }
        // Página ao vivo da janela Interagir (Navegador).
        if let Some(w) = &self.browser_window {
            full.push(w.id);
        }
        for id in &full {
            self.textures
                .update_monitor(ctx, *id, self.engine.input_frame(*id));
        }
        self.textures.retain_monitors(&full);
        if self.overlay.composer_open {
            self.textures
                .update_composer(ctx, self.engine.composer_frame());
        }
        let vertical = if self.snapshot.vertical.is_some() {
            // Tela cheia da vertical: prévia no tamanho inteiro (1080×1920).
            let full = self.screens.full_vertical();
            if full != self.vertical_full {
                self.vertical_full = full;
                self.engine.set_vertical_full_preview(full);
            }
            self.engine.vertical_preview()
        } else {
            self.vertical_full = false;
            None
        };
        self.textures.update_vertical(ctx, vertical);
    }

    /// Avisa uma vez por gravação quando o disco fica com pouco espaço.
    fn disk_warning(&mut self) {
        match self.snapshot.disk_low {
            Some(free) if !self.disk_warned => {
                self.disk_warned = true;
                self.toasts.error(format!(
                    "Pouco espaço no disco da gravação: {} GB livres.",
                    crate::widgets::decimal_br(format!("{:.1}", free as f64 / 1e9))
                ));
            }
            None => self.disk_warned = false,
            _ => {}
        }
    }

    /// Ao fechar a janela com transmissão ou gravação no ar, pede confirmação.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        let live = self.snapshot.recording.state.is_active()
            || self.snapshot.streams.iter().any(|s| s.state.is_active());
        let interface = self.engine.settings().interface;
        let wants = interface.confirm_close || (live && interface.confirm_close_when_live);
        if ctx.input(|i| i.viewport().close_requested()) && wants && !self.close_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        if !self.confirm_close {
            return;
        }
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("confirmar-fechar")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(
                RichText::new("Fechar o Sintonia Stream?")
                    .font(theme::titulo(17.0))
                    .color(color::text()),
            );
            ui.add_space(6.0);
            if live {
                ui.label(
                    RichText::new(
                        "Há transmissão e/ou gravação no ar: elas serão encerradas e os \
                         arquivos finalizados antes de fechar.",
                    )
                    .color(color::warning()),
                );
            } else {
                ui.label(
                    RichText::new("As entradas abertas serão fechadas.").color(color::text_dim()),
                );
            }
            if let Some(name) = self.preset_label() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "Mudanças não salvas no preset \"{name}\" se perdem (Ctrl+S salva)."
                    ))
                    .size(12.0)
                    .color(color::text_faint()),
                );
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if live { "Encerrar e fechar" } else { "Fechar" };
                    if crate::widgets::labeled_button(
                        ui,
                        Some(crate::icons::Icon::Close),
                        label,
                        egui::vec2(170.0, 32.0),
                        Some(color::program()),
                        true,
                    )
                    .clicked()
                    {
                        answer = Some(true);
                    }
                    let keep = if live { "Continuar no ar" } else { "Cancelar" };
                    if crate::dialogs::secondary_button(ui, keep).clicked() {
                        answer = Some(false);
                    }
                });
            });
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                answer = Some(false);
            }
        });
        match answer {
            Some(true) => {
                self.confirm_close = false;
                self.close_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(false) => self.confirm_close = false,
            None => {}
        }
    }

    fn missing_plugins_banner(&self, ui: &mut egui::Ui) {
        let missing = &self.engine.diagnostics().missing_elements;
        if missing.is_empty() {
            return;
        }
        egui::Panel::top("missing_plugins")
            .frame(
                Frame::new()
                    .fill(color::program())
                    .inner_margin(Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    crate::widgets::icon_label(ui, crate::icons::Icon::Warning, 16.0, color::on_color());
                    ui.label(
                        RichText::new(format!(
                            "Plugins do GStreamer ausentes: {}. Instale os pacotes \"good\", \"bad\", \"ugly\" e \"libav\".",
                            missing.join(", ")
                        ))
                        .color(color::on_color()),
                    );
                });
            });
    }
}

impl eframe::App for SintoniaApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tracing::info!("janela principal fechada");
        if let Some(on_exit) = self.on_exit {
            on_exit();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.screens.refresh_monitors(frame);
        self.snapshot = self.engine.snapshot();
        self.refresh_textures(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);
        self.collect_capture_results();
        self.collect_screen_request();
        self.collect_picked_files();
        self.collect_photo();

        self.missing_plugins_banner(ui);
        egui::Panel::top("menu_bar")
            .frame(
                Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("status_bar")
            .exact_size(24.0)
            .frame(
                Frame::new()
                    .fill(color::bg())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .inner_margin(Margin::symmetric(12, 2)),
            )
            .show(ui, |ui| self.status_bar(ui));
        egui::Panel::bottom("bottom_bar")
            .exact_size(50.0)
            .frame(
                Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| self.bottom_bar(ui));
        // Monitores 16:9 dimensionados pela largura (ou pela divisória); as
        // entradas ocupam o resto.
        let area = ui.available_size();
        let production_h = self.production_height(area);
        let production = egui::Panel::top("production")
            .exact_size(production_h)
            .show_separator_line(false)
            .frame(Frame::new().fill(color::bg()).inner_margin(Margin::same(6)))
            .show(ui, |ui| {
                if self.locked {
                    ui.disable();
                }
                self.production_area(ui);
            })
            .response
            .rect;
        egui::CentralPanel::default()
            .frame(Frame::new().fill(color::bg()).inner_margin(Margin::same(6)))
            .show(ui, |ui| {
                // Travado: entradas e produção não respondem a clique (o mixer de
                // áudio continua ajustável).
                self.inputs_area(ui);
            });
        self.production_splitter(ui, production, area);

        self.input_windows(&ctx);
        self.browser_window(&ctx);
        self.overlay_windows(&ctx);
        self.playlist_pick_valid();
        self.playlist_window(&ctx);
        self.screen_windows(&ctx);
        self.automation_window(&ctx);
        self.drag_ghost(&ctx);
        self.show_dialogs(&ctx);
        self.preset_frame(&ctx);
        self.handle_close_request(&ctx);
        self.disk_warning();
        self.toasts.show(&ctx);
        self.save_interface(&ctx);

        // Repinta no ritmo do vídeo do projeto.
        ctx.request_repaint_after(self.engine.format().frame_duration());
    }
}
