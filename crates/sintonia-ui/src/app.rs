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
    pub(crate) engine: Arc<Engine>,
    pub(crate) snapshot: EngineSnapshot,
    pub(crate) textures: TextureCache,
    pub(crate) toasts: Toasts,
    pub(crate) dialogs: Dialogs,
    /// Valor exibido na T-bar (0..1).
    pub(crate) tbar: f32,
    pub(crate) show_audio_mixer: bool,
    pub(crate) light_theme: bool,
    /// Ícone do Sintonia carregado como textura (marca no topo).
    pub(crate) brand: Option<egui::TextureHandle>,
}

impl std::fmt::Debug for SintoniaApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SintoniaApp").finish_non_exhaustive()
    }
}

impl SintoniaApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>) -> Self {
        let interface = engine.settings().interface;
        cc.egui_ctx.set_fonts(theme::fontes());
        theme::aplicar(&cc.egui_ctx, interface.light_theme);
        let snapshot = engine.snapshot();
        Self {
            brand: theme::textura_marca(&cc.egui_ctx),
            engine,
            snapshot,
            textures: TextureCache::default(),
            toasts: Toasts::default(),
            dialogs: Dialogs::default(),
            tbar: 0.0,
            show_audio_mixer: interface.show_audio_mixer,
            light_theme: interface.light_theme,
        }
    }

    /// Salva as preferências de interface quando mudam.
    pub(crate) fn save_interface(&mut self, ctx: &egui::Context) {
        if self.light_theme != theme::tema_claro() {
            theme::aplicar(ctx, self.light_theme);
        }
        let (light, mixer) = (self.light_theme, self.show_audio_mixer);
        let current = self.engine.settings().interface;
        if (current.light_theme != light || current.show_audio_mixer != mixer)
            && let Err(e) = self.engine.update_settings(|s| {
                s.interface.light_theme = light;
                s.interface.show_audio_mixer = mixer;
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

    /// Abre o seletor de arquivos do sistema.
    pub(crate) fn pick_files(&mut self) {
        let files = rfd::FileDialog::new()
            .set_title("Adicionar Entrada")
            .add_filter("Vídeo, imagem e áudio", crate::platform::MEDIA_EXTENSIONS)
            .add_filter("Todos os arquivos", &["*"])
            .pick_files();
        if let Some(files) = files {
            self.add_files(files);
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
        self.textures
            .update_preview(ctx, self.engine.preview_frame());
        self.textures
            .update_program(ctx, self.engine.program_frame());
        let ids: Vec<InputId> = self.snapshot.inputs.iter().map(|i| i.id).collect();
        for id in &ids {
            self.textures
                .update_thumb(ctx, *id, self.engine.input_thumbnail(*id));
        }
        self.textures.retain_thumbs(&ids);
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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.snapshot = self.engine.snapshot();
        self.refresh_textures(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);

        self.missing_plugins_banner(ui);
        egui::Panel::top("menu_bar")
            .frame(
                Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| self.menu_bar(ui));
        egui::Panel::bottom("bottom_bar")
            .exact_size(50.0)
            .frame(
                Frame::new()
                    .fill(color::panel())
                    .stroke(egui::Stroke::new(1.0, color::border()))
                    .inner_margin(Margin::symmetric(10, 8)),
            )
            .show(ui, |ui| self.bottom_bar(ui));
        // Monitores 16:9 dimensionados pela largura; as entradas ocupam o resto.
        let production_h = self.production_height(ui.available_size());
        egui::Panel::top("production")
            .exact_size(production_h)
            .show_separator_line(false)
            .frame(Frame::new().fill(color::bg()).inner_margin(Margin::same(6)))
            .show(ui, |ui| self.production_area(ui));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(color::bg()).inner_margin(Margin::same(6)))
            .show(ui, |ui| self.inputs_area(ui));

        self.show_dialogs(&ctx);
        self.toasts.show(&ctx);
        self.save_interface(&ctx);

        // Repinta no ritmo do vídeo do projeto.
        ctx.request_repaint_after(self.engine.format().frame_duration());
    }
}
