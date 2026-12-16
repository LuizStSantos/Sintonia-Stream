//! Overlays no modelo do vMix: as 4 camadas recebem qualquer entrada (botões
//! 1–4 da caixa); títulos são entradas feitas com modelos do Composer, com texto
//! editado no Editor de título e campos ligados a Fontes de dados.

mod channels;
mod composer;
mod editor;
mod rows;
mod sources;

use sintonia_engine::core::InputId;
use sintonia_engine::core::overlay::{OverlayModel, OverlaySettings, Rgba};

use crate::app::SintoniaApp;
use crate::dialogs::unsaved::CloseStep;
use crate::picker::Picker;

pub(crate) use editor::TitleEditor;

/// Estado das janelas de overlay.
#[derive(Default)]
pub(crate) struct OverlayUi {
    /// Janela "Camadas de overlay" (efeito, duração e tempo no ar de cada camada).
    pub channels_open: bool,
    pub composer_open: bool,
    pub sources_open: bool,
    /// Editor de título aberto (um por vez).
    pub editor: Option<TitleEditor>,

    // ---- Composer e Fontes de dados (rascunho compartilhado)
    draft: Option<OverlaySettings>,
    dirty: bool,
    /// Pergunta "Salvar as mudanças?" aberta (X da última das duas janelas).
    asking: bool,
    composer: composer::ComposerState,
    selected_source: Option<u32>,
    /// Escolha de imagem do Composer (fora da thread da UI).
    picker: Picker,
    /// Para que serve a janela de arquivos aberta pelo Composer.
    pick: ComposerPick,
    /// Exportação/importação de modelos rodando fora da thread da UI.
    package_job: Option<std::sync::mpsc::Receiver<PackageOutcome>>,
    /// Tamanho da imagem escolhida para uma camada, lido fora da thread da UI
    /// (a camada se ajusta a ele).
    image_fit: Option<std::sync::mpsc::Receiver<ImageFit>>,
}

/// Imagem escolhida no Composer e o tamanho dela (lido em segundo plano).
struct ImageFit {
    model: u32,
    layer: u32,
    path: std::path::PathBuf,
    /// A camada ainda não tinha imagem: pode ir para o tamanho natural dela.
    first: bool,
    /// Largura e altura em pixels (`None`: não deu para ler).
    size: Option<(u32, u32)>,
}

/// O que a janela de arquivos do Composer está escolhendo.
#[derive(Default)]
enum ComposerPick {
    /// Imagem da camada escolhida.
    #[default]
    Image,
    /// Onde salvar este modelo (como está no rascunho).
    Export(Box<OverlayModel>),
    /// Arquivo de modelo para trazer.
    Import,
}

/// Fim de uma exportação ou importação.
enum PackageOutcome {
    Exported {
        name: String,
        result: Result<sintonia_engine::model_package::Exported, String>,
    },
    Imported(Result<Vec<OverlayModel>, String>),
}

impl OverlayUi {
    /// Rascunho de modelos/fontes (cópia das configurações na primeira vez).
    fn draft(&mut self, app_settings: impl FnOnce() -> OverlaySettings) -> &mut OverlaySettings {
        self.draft.get_or_insert_with(app_settings)
    }
}

/// Linha de lista selecionável (texto à esquerda, cortado com "…", detalhe à
/// direita), com o contorno vermelho do Sintonia quando escolhida.
pub(crate) fn list_row(
    ui: &mut egui::Ui,
    selected: bool,
    icon: Option<crate::icons::Icon>,
    text: &str,
    detail: &str,
    faded: bool,
) -> egui::Response {
    use crate::theme::color;
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
    let painter = ui.painter_at(rect);
    let fill = if selected {
        color::panel_2()
    } else if resp.hovered() {
        color::button_hover()
    } else {
        egui::Color32::TRANSPARENT
    };
    painter.rect_filled(rect, egui::CornerRadius::same(6), fill);
    if selected {
        painter.rect_stroke(
            rect,
            egui::CornerRadius::same(6),
            egui::Stroke::new(1.0, color::program()),
            egui::StrokeKind::Inside,
        );
    }
    let fg = if faded {
        color::text_faint()
    } else {
        color::text()
    };
    let mut x = rect.min.x + 8.0;
    if let Some(icon) = icon {
        icon.paint(
            &painter,
            egui::Rect::from_center_size(
                egui::pos2(x + 7.0, rect.center().y),
                egui::Vec2::splat(14.0),
            ),
            color::text_dim(),
        );
        x += 22.0;
    }
    let detail_w = if detail.is_empty() { 0.0 } else { 72.0 };
    crate::widgets::paint_fit_text(
        &painter,
        egui::pos2(x, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text.to_owned(),
        egui::FontId::proportional(13.0),
        fg,
        rect.max.x - x - 8.0 - detail_w,
    );
    if !detail.is_empty() {
        crate::widgets::paint_fit_text(
            &painter,
            rect.right_center() - egui::vec2(8.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            detail.to_uppercase(),
            egui::FontId::monospace(10.0),
            color::text_dim(),
            detail_w,
        );
    }
    resp
}

/// Cor do modelo (RGBA sem pré-multiplicar) ↔ cor do egui.
pub(crate) fn to_color32(c: Rgba) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

pub(crate) fn from_color32(c: egui::Color32) -> Rgba {
    c.to_srgba_unmultiplied()
}

impl SintoniaApp {
    pub(crate) fn overlay_windows(&mut self, ctx: &egui::Context) {
        if self.overlay.channels_open {
            self.channels_window(ctx);
        }
        if self.overlay.editor.is_some() {
            self.title_editor_window(ctx);
        }
        if self.overlay.composer_open {
            self.composer_window(ctx);
        } else if self.overlay.composer.close_preview() {
            // Ninguém olhando: a prévia para de redesenhar (vídeo, letreiro).
            self.engine.composer_idle();
        }
        if self.overlay.sources_open {
            self.sources_window(ctx);
        }
        // Rascunho sem janela aberta: o X já perguntou; se ainda houver
        // mudanças (fechou por outro caminho), salva para não perder.
        if !self.overlay.composer_open && !self.overlay.sources_open {
            self.save_overlay_draft(false);
            self.overlay.draft = None;
            self.overlay.composer.clear_history();
        }
    }

    /// Abre o Editor de título da entrada `id`.
    pub(crate) fn open_title_editor(&mut self, id: InputId) {
        self.overlay.editor = Some(TitleEditor::new(id));
    }

    /// X do Composer ou das Fontes de dados. O rascunho é dos dois: só pergunta
    /// "Salvar as mudanças?" ao fechar a última das duas. Retorna se fecha.
    pub(crate) fn overlay_window_closes(
        &mut self,
        ctx: &egui::Context,
        window: &str,
        x_clicked: bool,
        other_open: bool,
    ) -> bool {
        let changed = self.overlay.dirty && !other_open;
        match crate::dialogs::unsaved::close_step(
            ctx,
            window,
            x_clicked,
            changed,
            &mut self.overlay.asking,
        ) {
            CloseStep::Close => {
                if !other_open {
                    // "Não salvar": o rascunho é jogado fora ao fechar.
                    self.overlay.dirty = false;
                }
                true
            }
            CloseStep::Save => {
                self.save_overlay_draft(true);
                !self.overlay.dirty
            }
            CloseStep::Open => false,
        }
    }

    /// Salva modelos e fontes em edição (`force`: mesmo sem alterações).
    pub(crate) fn save_overlay_draft(&mut self, force: bool) {
        if !(self.overlay.dirty || force) {
            return;
        }
        let Some(draft) = self.overlay.draft.clone() else {
            return;
        };
        // Só modelos e fontes: as camadas são configuradas na janela delas.
        let result = self.engine.update_settings(|s| {
            s.overlays.models = draft.models;
            s.overlays.sources = draft.sources;
        });
        match result {
            Ok(()) => {
                self.overlay.dirty = false;
                self.toasts.info("Modelos e fontes salvos");
            }
            Err(e) => self
                .toasts
                .error(format!("Falha ao salvar os overlays: {e}")),
        }
    }

    pub(crate) fn open_composer(&mut self, model: Option<u32>) {
        self.overlay.composer_open = true;
        let engine = &self.engine;
        let draft = self.overlay.draft(|| engine.overlay_settings());
        let first = draft.models.first().map(|m| m.id);
        self.overlay.composer.select_model(model.or(first));
    }

    pub(crate) fn open_sources(&mut self) {
        self.overlay.sources_open = true;
        let engine = &self.engine;
        let first = self
            .overlay
            .draft(|| engine.overlay_settings())
            .sources
            .first()
            .map(|s| s.id);
        if self.overlay.selected_source.is_none() {
            self.overlay.selected_source = first;
        }
    }
}
