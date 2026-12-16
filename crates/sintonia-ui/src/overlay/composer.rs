//! Composer: cria e edita modelos de overlay (camadas de texto, forma, imagem,
//! relógio e entrada), com a tela desenhada pelo mesmo renderizador que vai ao ar.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use egui::{Align, ComboBox, DragValue, Layout, Pos2, RichText, ScrollArea, Sense, Ui, vec2};
use sintonia_engine::core::overlay::{
    Animation, FieldBinding, FontFamily, LayerKind, OverlayLayer, OverlayModel, OverlaySettings,
    ScrollDirection, Shape, TextAlign, VideoFit, fields_in, title_values,
};
use sintonia_engine::core::state::InputKind;

use super::{ComposerPick, ImageFit, PackageOutcome, from_color32, to_color32};
use crate::app::SintoniaApp;
use crate::dialogs::{field_label, primary_button, section};
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{CenteredWindow, VirgulaDecimal};
use crate::widgets::{checkbox, icon_button, labeled_button, radio_value};

mod canvas;
mod history;

use history::{Gesture, History};

const LIST_W: f32 = 200.0;
const INSPECTOR_W: f32 = 360.0;
const HANDLE: f32 = 9.0;

/// Formatos de relógio prontos (o operador pode digitar outro).
const CLOCK_FORMATS: [(&str, &str); 6] = [
    ("%H:%M", "Hora (14:05)"),
    ("%H:%M:%S", "Hora com segundos"),
    ("%d/%m/%Y", "Data (01/12/2026)"),
    ("%d/%m %H:%M", "Data e hora"),
    ("%A", "Dia da semana (segunda-feira)"),
    ("%-d de %B de %Y", "Data por extenso"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Position,
    Content,
    Style,
    Animation,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Position, Self::Content, Self::Style, Self::Animation];

    const fn label(self) -> &'static str {
        match self {
            Self::Position => "Posição",
            Self::Content => "Conteúdo",
            Self::Style => "Estilo",
            Self::Animation => "Animação",
        }
    }
}

#[derive(Debug, Clone)]
struct Drag {
    /// Camadas arrastadas e onde estavam (x, y, largura, altura).
    layers: Vec<(u32, [f32; 4])>,
    resize: bool,
    start: Pos2,
}

/// Estado da janela do Composer.
#[derive(Debug, Default)]
pub(crate) struct ComposerState {
    model: Option<u32>,
    /// Camada principal (a que o inspetor mostra).
    layer: Option<u32>,
    /// Todas as camadas escolhidas (Ctrl/Shift soma; um grupo vem inteiro).
    selection: Vec<u32>,
    tab: Tab,
    /// Último desenho pedido (só pede de novo quando o modelo muda).
    sent: Option<u64>,
    drag: Option<Drag>,
    /// Guia sendo puxada da régua ou arrastada.
    guide_drag: Option<canvas::GuideDrag>,
    /// Início da caixa de seleção (arrastar num espaço vazio).
    marquee: Option<Pos2>,
    confirm_delete: bool,
    /// Janela ocupando a tela toda do programa.
    expanded: bool,
    /// Fundo liso em vez do quadriculado.
    plain_bg: bool,
    /// Réguas e guias escondidas.
    hide_rulers: bool,
    /// Ímã desligado (as camadas não grudam).
    no_snap: bool,
    /// Busca na lista de fontes do computador.
    font_search: String,
    /// "Repetir" ao tocar a animação na tela.
    repeat: bool,
    /// Linha de cada fonte de dados mostrada na tela. Só a prévia: a linha
    /// atual da fonte, que vale para os títulos no ar, não muda.
    preview_rows: HashMap<u32, usize>,
    /// Desfazer/refazer (Ctrl+Z; Ctrl+Shift+Z ou Ctrl+Y).
    history: History,
    /// Desfazer/Refazer clicado: vale no próximo quadro.
    step: Option<Step>,
}

/// Um passo do histórico pedido pelo teclado ou pelos botões.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Undo,
    Redo,
}

impl ComposerState {
    pub(crate) fn select_model(&mut self, id: Option<u32>) {
        self.model = id;
        self.layer = None;
        self.selection.clear();
        self.sent = None;
        self.drag = None;
        self.guide_drag = None;
        self.marquee = None;
        self.confirm_delete = false;
    }

    /// O Composer fechou: devolve `true` se a prévia estava ativa (a engine
    /// para de redesenhar) e pede o desenho de novo ao abrir.
    pub(crate) fn close_preview(&mut self) -> bool {
        self.sent.take().is_some()
    }

    /// Rascunho salvo ao fechar ou descartado: o histórico começa do zero.
    pub(crate) fn clear_history(&mut self) {
        self.history.clear();
        self.step = None;
    }

    /// Só esta camada escolhida.
    fn select_only(&mut self, id: u32) {
        self.layer = Some(id);
        self.selection = vec![id];
    }

    /// Escolhe a camada e o grupo dela. `add` (Ctrl/Shift) soma à seleção ou,
    /// se já estava, tira.
    fn pick(&mut self, model: &OverlayModel, id: Option<u32>, add: bool) {
        let Some(id) = id else {
            if !add {
                self.layer = None;
                self.selection.clear();
            }
            return;
        };
        let members = model.group_members(id);
        if add {
            if members.iter().all(|m| self.selection.contains(m)) {
                self.selection.retain(|s| !members.contains(s));
                if self.layer.is_some_and(|l| members.contains(&l)) {
                    self.layer = self.selection.last().copied();
                }
                return;
            }
            for m in members {
                if !self.selection.contains(&m) {
                    self.selection.push(m);
                }
            }
        } else {
            self.selection = members;
        }
        self.layer = Some(id);
    }

    /// Esquece camadas que não existem mais.
    fn prune(&mut self, model: &OverlayModel) {
        self.selection
            .retain(|id| model.layers.iter().any(|l| l.id == *id));
        if self
            .layer
            .is_some_and(|id| !model.layers.iter().any(|l| l.id == id))
        {
            self.layer = self.selection.last().copied();
        }
    }
}

/// Ação sobre as camadas escolhidas (botões e atalhos).
#[derive(Debug, Clone, Copy, PartialEq)]
enum SelectionAction {
    Duplicate,
    Group,
    /// Vincula a seleção (uma camada e o grupo dela) com esta outra camada.
    LinkWith(u32),
    Ungroup,
    Delete,
    Nudge(f32, f32),
}

enum LayerAction {
    Select(u32),
    ToggleVisible(usize),
    Up(usize),
    Down(usize),
}

fn kind_icon(kind: LayerKind) -> Icon {
    match kind {
        LayerKind::Text => Icon::TextT,
        LayerKind::Image => Icon::Image,
        LayerKind::Box => Icon::Square,
        LayerKind::Clock => Icon::Clock,
        LayerKind::Input => Icon::Camera,
    }
}

fn model_key(model: &OverlayModel, values: &HashMap<String, String>) -> u64 {
    let sorted: BTreeMap<&String, &String> = values.iter().collect();
    let mut h = DefaultHasher::new();
    // As guias só ajudam a montar: mexer nelas não pede desenho novo.
    format!("{:?}", model.layers).hash(&mut h);
    sorted.hash(&mut h);
    h.finish()
}

fn new_model(id: u32) -> OverlayModel {
    let mut text = OverlayLayer::new(1, LayerKind::Text);
    text.text = "{titulo}".into();
    text.fill = Some([0x14, 0x16, 0x1A, 0xE6]);
    text.x = 8.0;
    text.y = 74.0;
    text.width = 50.0;
    text.height = 10.0;
    OverlayModel {
        id,
        name: format!("Modelo {id}"),
        layers: vec![text],
        ..OverlayModel::default()
    }
}

impl SintoniaApp {
    pub(crate) fn composer_window(&mut self, ctx: &egui::Context) {
        let engine = std::sync::Arc::clone(&self.engine);
        let mut draft = self
            .overlay
            .draft
            .take()
            .unwrap_or_else(|| engine.overlay_settings());
        let before = draft.clone();
        // Ctrl+Z desfaz; Ctrl+Shift+Z ou Ctrl+Y refaz. Num campo de texto vale
        // o desfazer do próprio campo.
        let step = self.overlay.composer.step.take().or_else(|| {
            if ctx.text_edit_focused() {
                return None;
            }
            ctx.input_mut(|i| {
                if i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                {
                    Some(Step::Redo)
                } else if i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z) {
                    Some(Step::Undo)
                } else {
                    None
                }
            })
        });
        // Modelos depois do desfazer: daqui em diante é alteração nova.
        let stepped = step
            .filter(|step| self.composer_step(&mut draft, *step))
            .map(|_| draft.models.clone());
        // Arquivo escolhido na janela do sistema: imagem da camada, ou
        // exportar/importar modelo.
        if let Some(paths) = self.overlay.picker.take() {
            let pick = std::mem::take(&mut self.overlay.pick);
            if let Some(path) = paths.into_iter().next() {
                match pick {
                    ComposerPick::Image => {
                        let target = self.overlay.composer.model.zip(self.overlay.composer.layer);
                        let first = self.composer_layer_mut(&mut draft).map(|layer| {
                            let first = layer.image.is_none();
                            layer.image = Some(path.clone());
                            first
                        });
                        if let (Some((model, layer)), Some(first)) = (target, first) {
                            self.measure_image(
                                ctx,
                                ImageFit {
                                    model,
                                    layer,
                                    path,
                                    first,
                                    size: None,
                                },
                            );
                        }
                    }
                    ComposerPick::Export(model) => self.export_model(ctx, *model, path),
                    ComposerPick::Import => self.import_models(ctx, path),
                }
            }
        }
        self.package_results(&mut draft);
        self.fit_picked_image(&mut draft);
        if self
            .overlay
            .composer
            .model
            .is_none_or(|id| draft.model(id).is_none())
        {
            let first = draft.models.first().map(|m| m.id);
            self.overlay.composer.select_model(first);
        }

        // Atalhos (fora de campos de texto): Ctrl+D, Ctrl+G, Ctrl+Shift+G, Delete, setas
        // (Ctrl+Z e Ctrl+Y ficam lá em cima).
        if !ctx.egui_wants_keyboard_input()
            && let Some(action) = ctx.input_mut(|i| {
                let step = if i.modifiers.shift { 2.0 } else { 0.5 };
                if i.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::G,
                ) {
                    Some(SelectionAction::Ungroup)
                } else if i.consume_key(egui::Modifiers::COMMAND, egui::Key::G) {
                    Some(SelectionAction::Group)
                } else if i.consume_key(egui::Modifiers::COMMAND, egui::Key::D) {
                    Some(SelectionAction::Duplicate)
                } else if i.key_pressed(egui::Key::Delete) {
                    Some(SelectionAction::Delete)
                } else if i.key_pressed(egui::Key::ArrowLeft) {
                    Some(SelectionAction::Nudge(-step, 0.0))
                } else if i.key_pressed(egui::Key::ArrowRight) {
                    Some(SelectionAction::Nudge(step, 0.0))
                } else if i.key_pressed(egui::Key::ArrowUp) {
                    Some(SelectionAction::Nudge(0.0, -step))
                } else if i.key_pressed(egui::Key::ArrowDown) {
                    Some(SelectionAction::Nudge(0.0, step))
                } else {
                    None
                }
            })
        {
            self.composer_apply(&mut draft, action);
        }

        let mut open = true;
        let mut save = false;
        let title = RichText::new("Composer")
            .font(theme::titulo(16.0))
            .color(color::text());
        let window = if self.overlay.composer.expanded {
            // Ocupa a tela toda do programa (como maximizar).
            egui::Window::new(title)
                .id(egui::Id::unique("janela-composer-expandida"))
                .fixed_rect(ctx.content_rect().shrink(8.0))
                .resizable(false)
        } else {
            // Cabe em telas baixas (1366×768): nada fica escondido embaixo.
            let screen = ctx.content_rect();
            egui::Window::new(title)
                .default_size([
                    1260.0_f32.min(screen.width() - 24.0),
                    720.0_f32.min(screen.height() - 120.0),
                ])
                .min_size([1000.0, 580.0])
                .centered(
                    ctx,
                    egui::Id::unique("janela-composer"),
                    ctx.content_rect().center(),
                )
                .resizable(true)
        };
        window.collapsible(false).open(&mut open).show(ctx, |ui| {
            let h = ui.available_height().max(500.0);
            ui.horizontal_top(|ui| {
                // Tamanho exato: se a coluna passasse de `h`, a janela cresceria
                // um pouco a cada quadro até sair da tela.
                let (rect, _) = ui.allocate_exact_size(vec2(LIST_W, h), Sense::hover());
                let mut column = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                column.set_clip_rect(rect.expand(2.0).intersect(ui.clip_rect()));
                self.composer_models(&mut column, &mut draft);
                ui.separator();
                let gaps = ui.spacing().item_spacing.x * 3.0 + 12.0;
                let center_w = (ui.available_width() - INSPECTOR_W - gaps).max(420.0);
                ui.allocate_ui_with_layout(vec2(center_w, h), Layout::top_down(Align::Min), |ui| {
                    save = self.composer_center(ui, &mut draft);
                });
                ui.separator();
                ui.allocate_ui_with_layout(
                    vec2(INSPECTOR_W, h),
                    Layout::top_down(Align::Min),
                    |ui| self.composer_inspector(ui, &mut draft),
                );
            });
        });

        if draft != before {
            self.overlay.dirty = true;
        }
        // Mouse apertado (arrasto) ou digitando num campo: um passo só.
        let gesture = if ctx.input(|i| i.pointer.any_down()) {
            Some(Gesture::Pointer)
        } else if ctx.text_edit_focused() {
            ctx.memory(|m| m.focused()).map(Gesture::Typing)
        } else {
            None
        };
        let base = stepped.as_deref().unwrap_or(&before.models);
        self.overlay
            .composer
            .history
            .record(base, &draft.models, gesture);
        self.overlay.draft = Some(draft);
        if save {
            self.save_overlay_draft(true);
        }
        let sources_open = self.overlay.sources_open;
        if self.overlay_window_closes(ctx, "Composer", !open, sources_open) {
            self.overlay.composer_open = false;
        }
        self.composer_render_request();
    }

    /// Desfaz ou refaz um passo e mostra o modelo que ele mudou; `false` se
    /// não havia passo.
    fn composer_step(&mut self, draft: &mut OverlaySettings, step: Step) -> bool {
        let state = &mut self.overlay.composer;
        let old = draft.models.clone();
        let done = match step {
            Step::Undo => state.history.undo(&mut draft.models),
            Step::Redo => state.history.redo(&mut draft.models),
        };
        if !done {
            return false;
        }
        state.drag = None;
        state.guide_drag = None;
        state.marquee = None;
        if let Some(id) = history::changed_model(&old, &draft.models)
            && state.model != Some(id)
        {
            state.select_model(Some(id));
        }
        // Camada escolhida que o passo apagou sai da seleção.
        let layers: Vec<u32> = state
            .model
            .and_then(|id| draft.model(id))
            .map(|m| m.layers.iter().map(|l| l.id).collect())
            .unwrap_or_default();
        state.selection.retain(|id| layers.contains(id));
        if state.layer.is_some_and(|id| !layers.contains(&id)) {
            state.layer = state.selection.first().copied();
        }
        true
    }

    fn composer_model_mut<'a>(
        &self,
        draft: &'a mut OverlaySettings,
    ) -> Option<&'a mut OverlayModel> {
        let id = self.overlay.composer.model?;
        draft.models.iter_mut().find(|m| m.id == id)
    }

    fn composer_layer_mut<'a>(
        &self,
        draft: &'a mut OverlaySettings,
    ) -> Option<&'a mut OverlayLayer> {
        let layer = self.overlay.composer.layer?;
        self.composer_model_mut(draft)?
            .layers
            .iter_mut()
            .find(|l| l.id == layer)
    }

    /// Entradas que uma camada Entrada pode mostrar: número e nome (títulos não).
    fn layer_input_choices(&self) -> Vec<(u32, String)> {
        self.snapshot
            .inputs
            .iter()
            .filter(|i| i.kind != InputKind::Title && crate::panels::input_look::has_image(i))
            .filter_map(|i| Some((u32::try_from(i.number).ok()?, i.title.clone())))
            .collect()
    }

    /// Valores para desenhar no Composer: campo ligado a uma fonte de dados
    /// mostra a linha da prévia dela; os outros, o próprio `{campo}`, para ver
    /// onde fica.
    fn composer_values(&self, model: &OverlayModel) -> HashMap<String, String> {
        let fields = model.fields();
        let typed: BTreeMap<String, String> = fields
            .iter()
            .map(|f| (f.clone(), format!("{{{f}}}")))
            .collect();
        let rows = &self.overlay.composer.preview_rows;
        title_values(&fields, &typed, &model.bindings, |id| {
            let st = self.engine.data_status(id)?;
            let last = st.records.rows.len().saturating_sub(1);
            let row = rows.get(&id).copied().unwrap_or(st.selected_row).min(last);
            Some((st.records, row))
        })
    }

    /// Pede um desenho novo do modelo em edição quando ele muda.
    fn composer_render_request(&mut self) {
        let Some(model) = self
            .overlay
            .composer
            .model
            .and_then(|id| self.overlay.draft.as_ref()?.model(id).cloned())
        else {
            return;
        };
        let values = self.composer_values(&model);
        let key = model_key(&model, &values);
        if self.overlay.composer.sent != Some(key) {
            self.overlay.composer.sent = Some(key);
            self.engine.composer_render(model, values);
        }
    }

    /// Coluna dos modelos: lista, novo, duplicar e excluir.
    fn composer_models(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) {
        section(ui, "MODELOS");
        ui.add_space(4.0);
        let list_h = (ui.available_height() - 156.0).max(80.0);
        ScrollArea::vertical()
            .id_salt("composer-modelos")
            .max_height(list_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for m in &draft.models {
                    let selected = self.overlay.composer.model == Some(m.id);
                    if super::list_row(ui, selected, None, &m.name, &m.group, false).clicked()
                        && !selected
                    {
                        self.overlay.composer.select_model(Some(m.id));
                    }
                }
            });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let w = ui.available_width();
            let current = self.overlay.composer.model;
            // Levar o modelo para outro computador (arquivo com as imagens dentro).
            let free = !self.overlay.picker.busy() && self.overlay.package_job.is_none();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let half = vec2((w - 6.0) / 2.0, 28.0);
                let model = current.and_then(|id| draft.model(id)).cloned();
                if ui
                    .add_enabled(
                        free && model.is_some(),
                        egui::Button::new("Exportar…").min_size(half),
                    )
                    .on_hover_text(
                        "Salva este modelo num arquivo (com as imagens dentro) para \
                         abrir em outro computador",
                    )
                    .clicked()
                    && let Some(model) = model
                {
                    let name = model.name.clone();
                    self.overlay.pick = ComposerPick::Export(Box::new(model));
                    self.overlay.picker.save_model(ui.ctx(), name);
                }
                if ui
                    .add_enabled(free, egui::Button::new("Importar…").min_size(half))
                    .on_hover_text("Traz um modelo exportado em outro computador")
                    .clicked()
                {
                    self.overlay.pick = ComposerPick::Import;
                    self.overlay.picker.pick_model(ui.ctx());
                }
            });
            ui.add_space(2.0);
            if self.overlay.composer.confirm_delete {
                ui.horizontal(|ui| {
                    if ui.button("Não").clicked() {
                        self.overlay.composer.confirm_delete = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Excluir").color(color::on_color()))
                                .fill(color::program()),
                        )
                        .clicked()
                    {
                        draft.models.retain(|m| Some(m.id) != current);
                        let first = draft.models.first().map(|m| m.id);
                        self.overlay.composer.select_model(first);
                    }
                });
                ui.label(RichText::new("Excluir este modelo?").color(color::warning()));
            } else if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new("Excluir modelo").min_size(vec2(w, 28.0)),
                )
                .clicked()
            {
                self.overlay.composer.confirm_delete = true;
            }
            if ui
                .add_enabled(
                    current.is_some(),
                    egui::Button::new("Duplicar modelo").min_size(vec2(w, 28.0)),
                )
                .clicked()
                && let Some(m) = current.and_then(|id| draft.model(id)).cloned()
            {
                let id = draft.next_model_id();
                draft.models.push(OverlayModel {
                    id,
                    name: format!("{} (cópia)", m.name),
                    ..m
                });
                self.overlay.composer.select_model(Some(id));
            }
            if ui
                .add(egui::Button::new("+ Novo modelo").min_size(vec2(w, 28.0)))
                .clicked()
            {
                let id = draft.next_model_id();
                draft.models.push(new_model(id));
                self.overlay.composer.select_model(Some(id));
            }
        });
    }

    /// Grava o modelo num arquivo `.sintonia-modelo`, fora da thread da UI.
    fn export_model(&mut self, ctx: &egui::Context, model: OverlayModel, path: PathBuf) {
        self.package_job(ctx, move || {
            let result =
                sintonia_engine::model_package::export_models(std::slice::from_ref(&model), &path)
                    .map_err(|e| e.to_string());
            PackageOutcome::Exported {
                name: model.name,
                result,
            }
        });
    }

    /// Lê um arquivo de modelo (as imagens vão para a pasta de dados do
    /// programa), fora da thread da UI.
    fn import_models(&mut self, ctx: &egui::Context, path: PathBuf) {
        self.package_job(ctx, move || {
            let images = sintonia_engine::core::settings::Settings::model_images_dir()
                .unwrap_or_else(|| {
                    path.parent()
                        .map_or_else(std::env::temp_dir, std::path::Path::to_path_buf)
                        .join("Imagens dos modelos")
                });
            PackageOutcome::Imported(
                sintonia_engine::model_package::import_models(&path, &images)
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Lê o tamanho da imagem escolhida fora da thread da UI; a camada se
    /// ajusta quando chegar (`fit_picked_image`).
    fn measure_image(&mut self, ctx: &egui::Context, fit: ImageFit) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sintonia-imagem".into())
            .spawn(move || {
                let size = image::image_dimensions(&fit.path).ok();
                let _ = tx.send(ImageFit { size, ..fit });
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.overlay.image_fit = Some(rx);
        }
    }

    /// Imagem do tamanho do projeto ocupa a tela inteira; numa camada que
    /// ainda não tinha imagem, as outras entram no tamanho natural delas.
    fn fit_picked_image(&mut self, draft: &mut OverlaySettings) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.overlay.image_fit else {
            return;
        };
        let fit = match rx.try_recv() {
            Ok(fit) => fit,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.overlay.image_fit = None;
                return;
            }
        };
        self.overlay.image_fit = None;
        let Some(size) = fit.size else {
            return;
        };
        let format = self.engine.format();
        let layer = draft
            .models
            .iter_mut()
            .find(|m| m.id == fit.model)
            .and_then(|m| m.layers.iter_mut().find(|l| l.id == fit.layer));
        // Só se a camada ainda mostra a imagem escolhida.
        if let Some(layer) = layer.filter(|l| l.image.as_deref() == Some(fit.path.as_path())) {
            layer.fit_image(size, (format.width, format.height), fit.first);
        }
    }

    fn package_job(
        &mut self,
        ctx: &egui::Context,
        job: impl FnOnce() -> PackageOutcome + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sintonia-modelo".into())
            .spawn(move || {
                let _ = tx.send(job());
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.overlay.package_job = Some(rx),
            Err(e) => self.toasts.error(format!("Modelo: {e}")),
        }
    }

    /// Resultado da exportação/importação: aviso e, ao importar, os modelos
    /// entram no rascunho (com ids novos; "Salvar" guarda).
    fn package_results(&mut self, draft: &mut OverlaySettings) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.overlay.package_job else {
            return;
        };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.overlay.package_job = None;
                return;
            }
        };
        self.overlay.package_job = None;
        let plural = |n: usize, one: &str, many: &str| {
            if n == 1 {
                format!("1 {one}")
            } else {
                format!("{n} {many}")
            }
        };
        match outcome {
            PackageOutcome::Exported {
                name,
                result: Ok(report),
            } => {
                let mut text = format!("Modelo \"{name}\" exportado");
                if report.images > 0 {
                    text.push_str(&format!(
                        " com {} dentro",
                        plural(report.images, "imagem", "imagens")
                    ));
                }
                text.push('.');
                if report.missing.is_empty() {
                    self.toasts.info(text);
                } else {
                    let names: Vec<String> = report
                        .missing
                        .iter()
                        .map(|p| {
                            p.file_name().map_or_else(
                                || p.display().to_string(),
                                |n| n.to_string_lossy().into_owned(),
                            )
                        })
                        .collect();
                    self.toasts.error(format!(
                        "{text} Ficaram de fora (não encontradas): {}.",
                        names.join(", ")
                    ));
                }
            }
            PackageOutcome::Exported {
                name,
                result: Err(e),
            } => self.toasts.error(format!("Exportar \"{name}\": {e}")),
            PackageOutcome::Imported(Ok(models)) => {
                let count = models.len();
                let mut first = None;
                for mut model in models {
                    model.id = draft.next_model_id();
                    if draft.models.iter().any(|m| m.name == model.name) {
                        model.name = format!("{} (importado)", model.name);
                    }
                    first.get_or_insert(model.id);
                    draft.models.push(model);
                }
                self.overlay.composer.select_model(first);
                self.toasts.info(format!(
                    "{} — clique em Salvar para guardar.",
                    if count == 1 {
                        "Modelo importado".to_owned()
                    } else {
                        format!("{count} modelos importados")
                    }
                ));
            }
            PackageOutcome::Imported(Err(e)) => {
                self.toasts.error(format!("Importar modelo: {e}"));
            }
        }
    }

    /// Centro: nome do modelo, botões de camada, a tela e o rodapé (Salvar).
    /// Retorna verdadeiro se clicou em Salvar.
    fn composer_center(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) -> bool {
        let mut save = false;
        let source_names: Vec<(u32, String)> = draft
            .sources
            .iter()
            .map(|s| (s.id, s.name.clone()))
            .collect();
        let Some(model) = self.composer_model_mut(draft) else {
            ui.add_space(40.0);
            ui.label(RichText::new("Crie um modelo para começar.").color(color::text_dim()));
            return false;
        };
        let (can_undo, can_redo) = {
            let history = &self.overlay.composer.history;
            (history.can_undo(), history.can_redo())
        };
        ui.horizontal(|ui| {
            field_label(ui, "Nome");
            // Janela estreita: o nome encolhe antes de Desfazer/Expandir sumirem.
            let name_w = (ui.available_width() - 400.0).clamp(110.0, 200.0);
            ui.add(egui::TextEdit::singleline(&mut model.name).desired_width(name_w));
            field_label(ui, "Categoria");
            ui.add(
                egui::TextEdit::singleline(&mut model.group)
                    .desired_width(110.0)
                    .hint_text("ex.: Jornalismo"),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let expanded = self.overlay.composer.expanded;
                let (icon, text, tip) = if expanded {
                    (
                        Icon::PanelCollapse,
                        "Restaurar",
                        "Volta o Composer ao tamanho de janela",
                    )
                } else {
                    (
                        Icon::PanelExpand,
                        "Expandir",
                        "Composer na tela toda do programa",
                    )
                };
                if labeled_button(ui, Some(icon), text, vec2(118.0, 28.0), None, true)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.overlay.composer.expanded = !expanded;
                }
                ui.add_space(4.0);
                let steps = [
                    (
                        Step::Redo,
                        Icon::Redo,
                        can_redo,
                        "Refazer (Ctrl+Shift+Z ou Ctrl+Y)",
                    ),
                    (Step::Undo, Icon::Undo, can_undo, "Desfazer (Ctrl+Z)"),
                ];
                for (step, icon, enabled, tip) in steps {
                    if ui
                        .add_enabled_ui(enabled, |ui| icon_button(ui, icon, tip, None))
                        .inner
                        .clicked()
                    {
                        self.overlay.composer.step = Some(step);
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
        ui.add_space(6.0);
        let mut add = None;
        ui.horizontal(|ui| {
            section(ui, "ADICIONAR");
            // Tela estreita (janela num notebook): botões no tamanho do texto e
            // "Fontes de dados" só com o ícone, para nada ficar por baixo.
            let gap = ui.spacing().item_spacing.x;
            let pad = ui.spacing().button_padding.x * 2.0;
            let font = egui::TextStyle::Button.resolve(ui.style());
            let labels: Vec<String> = LayerKind::ALL
                .iter()
                .map(|k| format!("+ {}", k.label()))
                .collect();
            let natural: f32 = labels
                .iter()
                .map(|t| {
                    let galley =
                        ui.painter()
                            .layout_no_wrap(t.clone(), font.clone(), color::text());
                    galley.size().x + pad + gap
                })
                .sum();
            let count = labels.len() as f32;
            let avail = ui.available_width();
            const SOURCES_W: f32 = 150.0;
            let roomy = count * (84.0 + gap) + SOURCES_W + gap <= avail;
            let full_sources = roomy || natural + SOURCES_W + gap <= avail;
            let min_w = if roomy { 84.0 } else { 0.0 };
            for (kind, text) in LayerKind::ALL.into_iter().zip(labels) {
                if ui
                    .add(egui::Button::new(text).min_size(vec2(min_w, 26.0)))
                    .clicked()
                {
                    add = Some(kind);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Atalho: planilhas, feeds e APIs que preenchem os campos {nome}.
                let open = self.overlay.sources_open;
                let (text, width) = if full_sources {
                    ("Fontes de dados", SOURCES_W)
                } else {
                    ("", 34.0)
                };
                if labeled_button(
                    ui,
                    Some(Icon::Database),
                    text,
                    vec2(width, 28.0),
                    open.then(color::info),
                    true,
                )
                .on_hover_text(
                    "Fontes de dados: planilha (Google Sheets/CSV), RSS ou JSON que \
                     preenchem os campos {…}",
                )
                .clicked()
                {
                    self.overlay.sources_open = !open;
                }
            });
        });
        if let Some(kind) = add {
            let id = model.next_layer_id();
            let mut layer = OverlayLayer::new(id, kind);
            if kind == LayerKind::Input {
                // A próxima entrada com vídeo que o modelo ainda não usa; a
                // segunda vai para a metade direita (lado a lado).
                let used: Vec<u32> = model
                    .layers
                    .iter()
                    .filter(|l| l.kind == LayerKind::Input)
                    .map(|l| l.input)
                    .collect();
                let choices = self.layer_input_choices();
                if let Some((n, _)) = choices
                    .iter()
                    .find(|(n, _)| !used.contains(n))
                    .or(choices.first())
                {
                    layer.set_input(*n);
                }
                if used.len() % 2 == 1 {
                    layer.x = 51.0;
                }
            }
            model.layers.push(layer);
            self.overlay.composer.select_only(id);
            self.overlay.composer.tab = if kind == LayerKind::Box {
                Tab::Style
            } else {
                Tab::Content
            };
        }
        ui.add_space(6.0);

        // ---- tela 16:9 (quadriculado, réguas, guias, ímã): canvas.rs
        self.composer_canvas(ui, model);

        ui.add_space(6.0);
        self.preview_bar(ui, model, &source_names);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // Botão primeiro (direita), o texto ocupa o que sobra e corta com "…".
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.overlay.dirty {
                    "Salvar"
                } else {
                    "Salvo"
                };
                if primary_button(ui, label)
                    .on_hover_text(
                        "Use {campo} nos textos (ex.: {nome}): o texto de cada título feito \
                         com este modelo se edita no Editor de título.",
                    )
                    .clicked()
                {
                    save = true;
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let state = &mut self.overlay.composer;
                    let mut checker = !state.plain_bg;
                    if checkbox(ui, &mut checker, "Quadriculado")
                        .on_hover_text(
                            "Fundo quadriculado: o que fica de fora do desenho é transparente",
                        )
                        .changed()
                    {
                        state.plain_bg = !checker;
                    }
                    let mut rulers = !state.hide_rulers;
                    if checkbox(ui, &mut rulers, "Réguas e guias")
                        .on_hover_text(
                            "Arraste da régua para a tela para criar uma guia; arraste a guia \
                             para fora da tela para tirar",
                        )
                        .changed()
                    {
                        state.hide_rulers = !rulers;
                    }
                    let mut magnet = !state.no_snap;
                    if checkbox(ui, &mut magnet, "Ímã")
                        .on_hover_text(
                            "As camadas grudam nas guias, no centro e nas bordas da tela e nas \
                             outras camadas (segure Alt para soltar)",
                        )
                        .changed()
                    {
                        state.no_snap = !magnet;
                    }
                    if !model.guides.is_empty()
                        && ui
                            .button(format!("Tirar guias ({})", model.guides.len()))
                            .clicked()
                    {
                        model.guides.clear();
                    }
                });
            });
        });
        save
    }

    /// Embaixo da tela: tocar a animação (entrada, no ar, saída) e escolher a
    /// linha das fontes de dados ligadas que a tela mostra.
    fn preview_bar(&mut self, ui: &mut Ui, model: &OverlayModel, source_names: &[(u32, String)]) {
        // Só as ligações de campos que o modelo ainda usa.
        let fields = model.fields();
        let mut sources: Vec<u32> = model
            .bindings
            .iter()
            .filter(|(f, _)| fields.contains(f))
            .map(|(_, b)| b.source)
            .collect();
        sources.sort_unstable();
        sources.dedup();
        ui.horizontal(|ui| {
            let playing = self.engine.composer_playing();
            let (icon, text, tip) = if playing {
                (
                    Icon::Stop,
                    "Parar",
                    "Para a animação e mostra o modelo parado",
                )
            } else {
                (
                    Icon::Play,
                    "Tocar animação",
                    "Mostra a animação de entrada, 2 s no ar e a de saída, como numa camada \
                     de overlay (nada vai ao ar)",
                )
            };
            if labeled_button(
                ui,
                Some(icon),
                text,
                vec2(150.0, 28.0),
                playing.then(color::program),
                true,
            )
            .on_hover_text(tip)
            .clicked()
            {
                if playing {
                    self.engine.composer_stop();
                } else {
                    self.engine.composer_play(self.overlay.composer.repeat);
                }
            }
            if checkbox(ui, &mut self.overlay.composer.repeat, "Repetir")
                .on_hover_text(
                    "Toca de novo sem parar: mude duração e atraso na aba Animação e veja na hora",
                )
                .changed()
                && playing
            {
                self.engine.composer_play(self.overlay.composer.repeat);
            }
            if sources.is_empty() {
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for id in sources.iter().rev() {
                    let name = source_names
                        .iter()
                        .find(|(s, _)| s == id)
                        .map_or("Fonte apagada", |(_, n)| n.as_str());
                    let status = self.engine.data_status(*id);
                    let count = status.as_ref().map_or(0, |s| s.records.rows.len());
                    let current = status.as_ref().map_or(0, |s| s.selected_row);
                    let rows = &mut self.overlay.composer.preview_rows;
                    let row = rows
                        .get(id)
                        .copied()
                        .unwrap_or(current)
                        .min(count.saturating_sub(1));
                    let tip = "Linha da fonte que a tela do Composer mostra (só aqui: o que está \
                               no ar não muda)";
                    let next = icon_button(ui, Icon::ChevronRight, "Próxima linha", None);
                    let text = if count == 0 {
                        let loading = status.as_ref().is_some_and(|s| s.loading);
                        format!(
                            "{name}: {}",
                            if loading {
                                "carregando…"
                            } else {
                                "sem linhas"
                            }
                        )
                    } else {
                        format!("{name}: linha {} de {count}", row + 1)
                    };
                    ui.label(RichText::new(text).size(12.0).color(color::text_dim()))
                        .on_hover_text(tip);
                    let prev = icon_button(ui, Icon::ChevronLeft, "Linha anterior", None);
                    if count > 0 {
                        if next.clicked() {
                            rows.insert(*id, (row + 1) % count);
                        }
                        if prev.clicked() {
                            rows.insert(*id, row.checked_sub(1).unwrap_or(count - 1));
                        }
                    }
                }
            });
        });
    }

    /// Duplicar, agrupar, desagrupar, excluir ou empurrar as camadas escolhidas.
    fn composer_apply(&mut self, draft: &mut OverlaySettings, action: SelectionAction) {
        let Some(id) = self.overlay.composer.model else {
            return;
        };
        let Some(model) = draft.models.iter_mut().find(|m| m.id == id) else {
            return;
        };
        let state = &mut self.overlay.composer;
        state.prune(model);
        let sel = state.selection.clone();
        if sel.is_empty() {
            return;
        }
        match action {
            SelectionAction::Duplicate => {
                let copies = model.duplicate_layers(&sel);
                state.layer = copies.last().copied();
                state.selection = copies;
            }
            SelectionAction::Group => {
                model.group_layers(&sel);
            }
            SelectionAction::LinkWith(other) => {
                let mut ids = sel.clone();
                for m in model.group_members(other) {
                    if !ids.contains(&m) {
                        ids.push(m);
                    }
                }
                model.group_layers(&ids);
                state.selection = ids;
            }
            SelectionAction::Ungroup => model.ungroup_layers(&sel),
            SelectionAction::Delete => {
                model.remove_layers(&sel);
                state.selection.clear();
                state.layer = None;
            }
            SelectionAction::Nudge(dx, dy) => model.move_layers(&sel, dx, dy),
        }
    }

    /// Direita: lista de camadas e o inspetor da camada escolhida.
    fn composer_inspector(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) {
        // Fontes de dados e as colunas delas (aba Conteúdo: ligar os campos).
        let sources: Vec<SourceColumns> = draft
            .sources
            .iter()
            .map(|s| {
                let status = self.engine.data_status(s.id);
                SourceColumns {
                    id: s.id,
                    name: s.name.clone(),
                    columns: status
                        .as_ref()
                        .map(|st| st.records.columns.clone())
                        .unwrap_or_default(),
                    loading: status.is_some_and(|st| st.loading),
                }
            })
            .collect();
        let Some(model) = self.composer_model_mut(draft) else {
            return;
        };
        section(ui, "CAMADAS (A DE CIMA APARECE NA FRENTE)");
        ui.add_space(4.0);
        // Ações sobre a seleção (uma ou várias camadas).
        let sel = self.overlay.composer.selection.clone();
        let groups: Vec<Option<u32>> = model
            .layers
            .iter()
            .filter(|l| sel.contains(&l.id))
            .map(|l| l.group)
            .collect();
        let one_group =
            groups.first().copied().flatten().is_some() && groups.iter().all(|g| *g == groups[0]);
        let mut sel_action = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if labeled_button(
                ui,
                Some(Icon::Copy),
                "Duplicar",
                vec2(100.0, 28.0),
                None,
                !sel.is_empty(),
            )
            .on_hover_text("Cria uma cópia das camadas escolhidas (Ctrl+D)")
            .clicked()
            {
                sel_action = Some(SelectionAction::Duplicate);
            }
            if one_group {
                if labeled_button(
                    ui,
                    Some(Icon::Unlink),
                    "Desvincular",
                    vec2(124.0, 28.0),
                    None,
                    true,
                )
                .on_hover_text(
                    "Solta as camadas: cada uma volta a ser escolhida e movida sozinha \
                     (Ctrl+Shift+G)",
                )
                .clicked()
                {
                    sel_action = Some(SelectionAction::Ungroup);
                }
            } else if sel.len() == 1 {
                // Uma camada escolhida: a lista das outras para vincular com ela.
                let link = labeled_button(
                    ui,
                    Some(Icon::Link),
                    "Vincular…",
                    vec2(124.0, 28.0),
                    None,
                    model.layers.len() >= 2,
                )
                .on_hover_text(
                    "Vincula esta camada com outras (imagem com imagem, texto…): \
                     clicar numa escolhe todas e elas se movem juntas",
                );
                egui::Popup::menu(&link)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.label(
                            RichText::new("Vincular com")
                                .size(11.0)
                                .strong()
                                .color(color::text_dim()),
                        );
                        let mine = model.group_members(sel[0]);
                        for l in model.layers.iter().rev().filter(|l| !mine.contains(&l.id)) {
                            if ui.button(&l.name).clicked() {
                                sel_action = Some(SelectionAction::LinkWith(l.id));
                            }
                        }
                    });
            } else if labeled_button(
                ui,
                Some(Icon::Link),
                "Vincular",
                vec2(124.0, 28.0),
                None,
                sel.len() >= 2,
            )
            .on_hover_text(
                "Vincula as camadas escolhidas: clicar numa escolhe todas e elas se movem \
                 juntas (Ctrl+G). Para escolher várias: Ctrl/Shift + clique ou arraste num \
                 espaço vazio da tela.",
            )
            .clicked()
            {
                sel_action = Some(SelectionAction::Group);
            }
            if labeled_button(
                ui,
                Some(Icon::Trash),
                "Excluir",
                vec2(92.0, 28.0),
                None,
                !sel.is_empty(),
            )
            .on_hover_text("Apaga as camadas escolhidas (Delete)")
            .clicked()
            {
                sel_action = Some(SelectionAction::Delete);
            }
        });
        ui.add_space(4.0);
        let mut action = None;
        let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let n = model.layers.len();
        let primary = self.overlay.composer.layer;
        ScrollArea::vertical()
            .id_salt("composer-camadas")
            // Expandido sobra altura: a lista mostra mais camadas.
            .max_height((ui.available_height() * 0.4).max(170.0))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (idx, l) in model.layers.iter().enumerate().rev() {
                    let selected = sel.contains(&l.id);
                    let is_primary = primary == Some(l.id) && sel.len() == 1;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let icons = if is_primary { 3.0 } else { 1.0 };
                        let name_w = ui.available_width() - icons * 30.0;
                        let detail = if l.group.is_some() { "vinculada" } else { "" };
                        let row = ui.allocate_ui(vec2(name_w.max(60.0), 28.0), |ui| {
                            super::list_row(
                                ui,
                                selected,
                                Some(kind_icon(l.kind)),
                                &l.name,
                                detail,
                                !l.visible,
                            )
                        });
                        if row.inner.clicked() {
                            action = Some(LayerAction::Select(l.id));
                        }
                        let eye = if l.visible {
                            None
                        } else {
                            Some(color::text_faint())
                        };
                        if icon_button(ui, Icon::Eye, "Mostrar/ocultar", eye).clicked() {
                            action = Some(LayerAction::ToggleVisible(idx));
                        }
                        if is_primary {
                            if icon_button(ui, Icon::ChevronUp, "Para a frente", None).clicked()
                                && idx + 1 < n
                            {
                                action = Some(LayerAction::Up(idx));
                            }
                            if icon_button(ui, Icon::ChevronDown, "Para trás", None).clicked()
                                && idx > 0
                            {
                                action = Some(LayerAction::Down(idx));
                            }
                        }
                    });
                }
            });
        match action {
            Some(LayerAction::Select(id)) => self.overlay.composer.pick(model, Some(id), additive),
            Some(LayerAction::ToggleVisible(i)) => {
                if let Some(l) = model.layers.get_mut(i) {
                    l.visible = !l.visible;
                }
            }
            Some(LayerAction::Up(i)) => model.layers.swap(i, i + 1),
            Some(LayerAction::Down(i)) => model.layers.swap(i, i - 1),
            None => {}
        }
        if let Some(a) = sel_action {
            self.composer_apply(draft, a);
        }
        let Some(model) = self.composer_model_mut(draft) else {
            return;
        };
        if sel.len() > 1 {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{} camadas escolhidas: arraste na tela para mover todas. O inspetor \
                     mostra a última clicada.",
                    sel.len()
                ))
                .size(11.5)
                .color(color::text_dim()),
            );
        }
        ui.add_space(6.0);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for tab in Tab::ALL {
                if ui
                    .selectable_label(self.overlay.composer.tab == tab, tab.label())
                    .clicked()
                {
                    self.overlay.composer.tab = tab;
                }
            }
        });
        ui.separator();
        let tab = self.overlay.composer.tab;
        let layer_id = self.overlay.composer.layer;
        let mut pick_image = false;
        let choices = self.layer_input_choices();
        let font_missing = layer_id
            .and_then(|id| model.layers.iter().find(|l| l.id == id))
            .is_some_and(|l| {
                !l.font_name.is_empty()
                    && self.engine.system_font_installed(&l.font_name) == Some(false)
            });
        let mut fonts = FontChoice {
            installed: self.engine.system_fonts(),
            missing: font_missing,
            search: std::mem::take(&mut self.overlay.composer.font_search),
        };
        let format = self.engine.format();
        let aspect = format.width as f32 / format.height.max(1) as f32;
        let mut open_sources = false;
        ScrollArea::vertical()
            .id_salt("composer-inspetor")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let OverlayModel {
                    layers, bindings, ..
                } = &mut *model;
                let Some(layer) = layer_id.and_then(|id| layers.iter_mut().find(|l| l.id == id))
                else {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Escolha uma camada na lista ou clique nela na tela.")
                            .color(color::text_dim()),
                    );
                    return;
                };
                match tab {
                    Tab::Position => position_tab(ui, layer),
                    Tab::Content => {
                        pick_image = content_tab(ui, layer, &choices);
                        open_sources = data_links(ui, layer, bindings, &sources);
                    }
                    Tab::Style => style_tab(ui, layer, &mut fonts, aspect),
                    Tab::Animation => animation_tab(ui, layer),
                }
            });
        self.overlay.composer.font_search = fonts.search;
        if open_sources {
            self.overlay.sources_open = true;
        }
        if pick_image {
            let ctx = self.egui_ctx.clone();
            self.overlay.pick = ComposerPick::Image;
            self.overlay.picker.pick_image(&ctx);
        }
    }
}

fn grid(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([12.0, 8.0])
        .min_col_width(96.0)
        .show(ui, add);
}

fn percent(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    field_label(ui, label);
    ui.add(
        DragValue::new(v)
            .range(range)
            .speed(0.2)
            .max_decimals(1)
            .virgula()
            .suffix(" %"),
    );
    ui.end_row();
}

fn position_tab(ui: &mut Ui, layer: &mut OverlayLayer) {
    grid(ui, "composer-posicao", |ui| {
        field_label(ui, "Nome");
        ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(180.0));
        ui.end_row();
        percent(ui, "X", &mut layer.x, -50.0..=150.0);
        percent(ui, "Y", &mut layer.y, -50.0..=150.0);
        percent(ui, "Largura", &mut layer.width, 1.0..=200.0);
        percent(ui, "Altura", &mut layer.height, 1.0..=200.0);
        field_label(ui, "Opacidade");
        let mut op = layer.opacity * 100.0;
        if ui
            .add(
                egui::Slider::new(&mut op, 0.0..=100.0)
                    .suffix(" %")
                    .fixed_decimals(0),
            )
            .changed()
        {
            layer.opacity = op / 100.0;
        }
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new("Posição e tamanho em % da tela: o modelo serve para qualquer resolução.")
            .size(11.5)
            .color(color::text_dim()),
    );
}

/// Retorna verdadeiro se pediu para escolher uma imagem. `inputs`: as entradas
/// que uma camada Entrada pode mostrar (número, nome).
fn content_tab(ui: &mut Ui, layer: &mut OverlayLayer, inputs: &[(u32, String)]) -> bool {
    let mut pick = false;
    match layer.kind {
        LayerKind::Input => {
            field_label(ui, "Entrada");
            let current = inputs.iter().find(|(n, _)| *n == layer.input).map_or_else(
                || {
                    if layer.input == 0 {
                        "Escolha…".to_owned()
                    } else {
                        format!("{} · (não existe agora)", layer.input)
                    }
                },
                |(n, t)| format!("{n} · {t}"),
            );
            ComboBox::from_id_salt("composer-entrada")
                .width(ui.available_width().min(260.0))
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (n, title) in inputs {
                        let text = format!("{n} · {title}");
                        if ui.selectable_label(layer.input == *n, text).clicked() {
                            layer.set_input(*n);
                        }
                    }
                });
            if inputs.is_empty() {
                ui.label(
                    RichText::new("Nenhuma entrada com vídeo ainda: adicione as câmeras primeiro.")
                        .size(11.5)
                        .color(color::text_dim()),
                );
            }
            ui.add_space(6.0);
            field_label(ui, "Encaixe");
            for fit in VideoFit::ALL {
                radio_value(ui, &mut layer.fit, fit, fit.label());
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "O vídeo ao vivo da entrada, pelo número dela: se mudar \
                     a ordem das entradas, confira aqui. Cor, chroma key e recorte da entrada \
                     valem também. O som não vem junto — use o mixer de áudio.",
                )
                .size(11.5)
                .color(color::text_dim()),
            );
        }
        LayerKind::Text => {
            field_label(ui, "Texto");
            ui.add(
                egui::TextEdit::multiline(&mut layer.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .hint_text("ex.: {nome}"),
            );
            ui.label(
                RichText::new(
                    "{campo} é preenchido antes de ir ao ar ou pela fonte de dados. \
                     Para o texto correr (letreiro), veja a aba Animação.",
                )
                .size(11.5)
                .color(color::text_dim()),
            );
        }
        LayerKind::Image => {
            field_label(ui, "Arquivo (PNG ou JPG)");
            let mut path = layer
                .image
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut path)
                        .desired_width(f32::INFINITY)
                        .hint_text("caminho da imagem ou {campo}"),
                )
                .changed()
            {
                layer.image = (!path.trim().is_empty()).then(|| PathBuf::from(path.trim()));
            }
            if ui.button("Escolher imagem…").clicked() {
                pick = true;
            }
            ui.label(
                RichText::new(
                    "A imagem cabe inteira no retângulo, sem distorcer. Escolhida do \
                     tamanho do projeto, ocupa a tela inteira; numa camada nova, entra \
                     no tamanho dela.",
                )
                .size(11.5)
                .color(color::text_dim()),
            );
        }
        LayerKind::Clock => {
            field_label(ui, "Formato");
            let current = CLOCK_FORMATS
                .iter()
                .find(|(f, _)| *f == layer.clock_format)
                .map_or("Personalizado", |(_, l)| *l);
            ComboBox::from_id_salt("composer-relogio")
                .width(220.0)
                .selected_text(current)
                .show_ui(ui, |ui| {
                    for (f, l) in CLOCK_FORMATS {
                        if ui.selectable_label(layer.clock_format == f, l).clicked() {
                            layer.clock_format = f.to_owned();
                        }
                    }
                });
            ui.add(egui::TextEdit::singleline(&mut layer.clock_format).desired_width(220.0));
            ui.label(
                RichText::new(
                    "%H hora, %M minuto, %S segundo, %d dia, %m mês, %Y ano\n\
                     %A dia da semana, %B mês por extenso, %-d dia sem o zero",
                )
                .size(11.5)
                .color(color::text_dim()),
            );
        }
        LayerKind::Box => {
            ui.label(
                RichText::new(
                    "Forma (retângulo, círculo, triângulo, estrela…): o tipo, a cor e o \
                     contorno ficam na aba Estilo.",
                )
                .color(color::text_dim()),
            );
        }
    }
    pick
}

/// Uma fonte de dados e as colunas dela (para ligar campos no Composer).
struct SourceColumns {
    id: u32,
    name: String,
    columns: Vec<String>,
    loading: bool,
}

/// Liga os campos `{…}` da camada a colunas de fontes de dados: a tela do
/// Composer mostra os dados e títulos novos do modelo já começam ligados.
/// Devolve `true` para abrir a janela Fontes de dados.
fn data_links(
    ui: &mut Ui,
    layer: &OverlayLayer,
    bindings: &mut BTreeMap<String, FieldBinding>,
    sources: &[SourceColumns],
) -> bool {
    let mut fields = fields_in(&layer.text);
    if let Some(img) = layer.image.as_ref().and_then(|p| p.to_str()) {
        for f in fields_in(img) {
            if !fields.contains(&f) {
                fields.push(f);
            }
        }
    }
    if fields.is_empty() || !matches!(layer.kind, LayerKind::Text | LayerKind::Image) {
        return false;
    }
    ui.add_space(10.0);
    section(ui, "FONTE DE DADOS");
    ui.add_space(4.0);
    let mut open = false;
    if sources.is_empty() {
        ui.label(
            RichText::new(
                "Nenhuma fonte de dados ainda. Crie uma (planilha, RSS ou JSON) para ver \
                 os dados de verdade nesta tela.",
            )
            .size(11.5)
            .color(color::text_dim()),
        );
        if labeled_button(
            ui,
            Some(Icon::Database),
            "Fontes de dados…",
            vec2(160.0, 28.0),
            None,
            true,
        )
        .clicked()
        {
            open = true;
        }
        return open;
    }
    let name_of = |id: u32| {
        sources
            .iter()
            .find(|s| s.id == id)
            .map_or("Fonte apagada", |s| s.name.as_str())
    };
    grid(ui, "composer-ligacoes", |ui| {
        for field in &fields {
            field_label(ui, &format!("{{{field}}}"));
            let current = bindings.get(field).cloned();
            let text = current.as_ref().map_or_else(
                || "Sem fonte".to_owned(),
                |b| format!("{} › {}", name_of(b.source), b.column),
            );
            let mut choice: Option<Option<FieldBinding>> = None;
            ComboBox::from_id_salt(("composer-ligacao", field.as_str()))
                .width(200.0)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(current.is_none(), "Sem fonte (mostra o {campo})")
                        .clicked()
                    {
                        choice = Some(None);
                    }
                    for s in sources {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(&s.name)
                                .size(11.0)
                                .strong()
                                .color(color::text_dim()),
                        );
                        if s.columns.is_empty() {
                            let why = if s.loading {
                                "carregando…"
                            } else {
                                "sem colunas (veja a fonte)"
                            };
                            ui.label(RichText::new(why).size(11.0).color(color::text_faint()));
                        }
                        for c in &s.columns {
                            let on = current
                                .as_ref()
                                .is_some_and(|b| b.source == s.id && &b.column == c);
                            if ui.selectable_label(on, format!("   {c}")).clicked() {
                                choice = Some(Some(FieldBinding {
                                    source: s.id,
                                    column: c.clone(),
                                    row: None,
                                }));
                            }
                        }
                    }
                });
            match choice {
                Some(Some(b)) => {
                    bindings.insert(field.clone(), b);
                }
                Some(None) => {
                    bindings.remove(field);
                }
                None => {}
            }
            ui.end_row();
        }
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "A tela mostra os dados da fonte (troque a linha embaixo dela). Títulos novos \
             feitos com este modelo já começam ligados assim; cada título troca no Editor \
             de título.",
        )
        .size(11.5)
        .color(color::text_dim()),
    );
    open
}

fn color_row(ui: &mut Ui, label: &str, c: &mut [u8; 4]) {
    field_label(ui, label);
    let mut c32 = to_color32(*c);
    if egui::color_picker::color_edit_button_srgba(
        ui,
        &mut c32,
        egui::color_picker::Alpha::OnlyBlend,
    )
    .changed()
    {
        *c = from_color32(c32);
    }
    ui.end_row();
}

/// Fontes que o inspetor oferece: as embutidas e as do computador.
struct FontChoice {
    /// Uma por estilo ("Gotham Bold"); `None` enquanto a busca das fontes do
    /// computador não terminou.
    installed: Option<&'static [String]>,
    /// A fonte do computador da camada não está instalada aqui.
    missing: bool,
    search: String,
}

fn style_tab(ui: &mut Ui, layer: &mut OverlayLayer, fonts: &mut FontChoice, aspect: f32) {
    match layer.kind {
        LayerKind::Input => return input_style(ui, layer),
        LayerKind::Box => return shape_style(ui, layer, aspect),
        _ => {}
    }
    grid(ui, "composer-estilo", |ui| {
        if matches!(layer.kind, LayerKind::Text | LayerKind::Clock) {
            field_label(ui, "Fonte");
            font_combo(ui, layer, fonts);
            ui.end_row();
            if fonts.missing {
                field_label(ui, "");
                ui.label(
                    RichText::new(format!(
                        "Não instalada neste computador: sai com {}.",
                        layer.font.label()
                    ))
                    .size(11.5)
                    .color(color::warning()),
                );
                ui.end_row();
            }
            field_label(ui, "Tamanho");
            ui.add(
                DragValue::new(&mut layer.font_size)
                    .range(0.5..=40.0)
                    .speed(0.05)
                    .max_decimals(1)
                    .virgula()
                    .suffix(" % da altura"),
            );
            ui.end_row();
            field_label(ui, "");
            checkbox(ui, &mut layer.bold, "Negrito");
            ui.end_row();
            color_row(ui, "Cor do texto", &mut layer.color);
            field_label(ui, "Alinhamento");
            ComboBox::from_id_salt("composer-alinhamento")
                .selected_text(layer.align.label())
                .show_ui(ui, |ui| {
                    for a in TextAlign::ALL {
                        ui.selectable_value(&mut layer.align, a, a.label());
                    }
                });
            ui.end_row();
        }
        field_label(ui, "Fundo");
        let mut has_fill = layer.fill.is_some();
        if checkbox(ui, &mut has_fill, "Com fundo").changed() {
            layer.fill = has_fill.then_some([0x14, 0x16, 0x1A, 0xE6]);
        }
        ui.end_row();
        if let Some(fill) = layer.fill.as_mut() {
            color_row(ui, "Cor do fundo", fill);
            field_label(ui, "Forma");
            ComboBox::from_id_salt("composer-forma")
                .height(400.0)
                .selected_text(layer.shape.label())
                .show_ui(ui, |ui| {
                    for s in Shape::ALL {
                        ui.selectable_value(&mut layer.shape, s, s.label());
                    }
                });
            ui.end_row();
            if layer.shape.has_corner_radius() {
                field_label(ui, "Cantos");
                ui.add(
                    DragValue::new(&mut layer.radius)
                        .range(0.0..=50.0)
                        .speed(0.05)
                        .max_decimals(1)
                        .virgula()
                        .suffix(" % da altura"),
                );
                ui.end_row();
            }
        }
    });
}

/// Lista de fontes: as do Sintonia e, com busca, as instaladas no computador.
fn font_combo(ui: &mut Ui, layer: &mut OverlayLayer, fonts: &mut FontChoice) {
    let current = if layer.font_name.is_empty() {
        layer.font.label().to_owned()
    } else {
        layer.font_name.clone()
    };
    ComboBox::from_id_salt("composer-fonte")
        .width(220.0)
        .height(420.0)
        .selected_text(current)
        // A busca é um campo dentro da lista: clicar nele não pode fechar.
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.label(
                RichText::new("Do Sintonia")
                    .size(11.0)
                    .color(color::text_dim()),
            );
            for f in FontFamily::ALL {
                let on = layer.font_name.is_empty() && layer.font == f;
                if ui.selectable_label(on, f.label()).clicked() {
                    layer.font = f;
                    layer.font_name.clear();
                    ui.close();
                }
            }
            ui.separator();
            ui.label(
                RichText::new("Do computador")
                    .size(11.0)
                    .color(color::text_dim()),
            );
            let Some(installed) = fonts.installed else {
                ui.label(RichText::new("Procurando as fontes…").color(color::text_dim()));
                return;
            };
            ui.add(
                egui::TextEdit::singleline(&mut fonts.search)
                    .desired_width(f32::INFINITY)
                    .hint_text("Buscar fonte ou estilo (ex.: Bold)…"),
            );
            let query = fonts.search.trim().to_lowercase();
            let found: Vec<&String> = installed
                .iter()
                .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
                .collect();
            if found.is_empty() {
                ui.label(
                    RichText::new(if installed.is_empty() {
                        "Nenhuma fonte encontrada no computador."
                    } else {
                        "Nenhuma fonte com esse nome."
                    })
                    .color(color::text_dim()),
                );
                return;
            }
            let row_h = ui.text_style_height(&egui::TextStyle::Button) + 4.0;
            ScrollArea::vertical()
                .id_salt("composer-fontes-pc")
                .max_height(300.0)
                .auto_shrink([false, true])
                .show_rows(ui, row_h, found.len(), |ui, rows| {
                    for name in &found[rows] {
                        if ui
                            .selectable_label(layer.font_name == **name, name.as_str())
                            .clicked()
                        {
                            // O estilo escolhido já diz o peso ("Gotham Thin"
                            // sai fino); Negrito de novo vira o negrito da família.
                            layer.font_name = (*name).clone();
                            layer.bold = false;
                            ui.close();
                        }
                    }
                });
        });
}

/// Estilo da camada Forma: tipo, cantos, preenchimento, contorno e o botão
/// que deixa a forma "perfeita" (quadrado, círculo).
fn shape_style(ui: &mut Ui, layer: &mut OverlayLayer, aspect: f32) {
    grid(ui, "composer-estilo-forma", |ui| {
        field_label(ui, "Forma");
        ComboBox::from_id_salt("composer-forma")
            .height(400.0)
            .width(200.0)
            .selected_text(layer.shape.label())
            .show_ui(ui, |ui| {
                for s in Shape::ALL {
                    ui.selectable_value(&mut layer.shape, s, s.label());
                }
            });
        ui.end_row();
        if layer.shape.has_corner_radius() {
            field_label(ui, "Cantos");
            ui.add(
                DragValue::new(&mut layer.radius)
                    .range(0.0..=50.0)
                    .speed(0.05)
                    .max_decimals(1)
                    .virgula()
                    .suffix(" % da altura"),
            );
            ui.end_row();
        }
        field_label(ui, "Proporção");
        if ui
            .button("Largura = altura")
            .on_hover_text(
                "Deixa a camada com a mesma largura e altura na tela: o retângulo vira \
                 quadrado e a elipse vira círculo.",
            )
            .clicked()
        {
            layer.square_up(aspect);
        }
        ui.end_row();
        field_label(ui, "Preenchimento");
        let mut has_fill = layer.fill.is_some();
        if checkbox(ui, &mut has_fill, "Preenchida").changed() {
            layer.fill = has_fill.then_some([0xE4, 0x37, 0x2B, 0xFF]);
        }
        ui.end_row();
        if let Some(fill) = layer.fill.as_mut() {
            color_row(ui, "Cor", fill);
        }
        field_label(ui, "Contorno");
        ui.add(
            DragValue::new(&mut layer.border)
                .range(0.0..=10.0)
                .speed(0.02)
                .max_decimals(2)
                .virgula()
                .suffix(" % da altura"),
        );
        ui.end_row();
        if layer.border > 0.0 {
            color_row(ui, "Cor do contorno", &mut layer.color);
        }
    });
    if layer.fill.is_none() && layer.border <= 0.0 {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Sem preenchimento e sem contorno a forma não aparece.")
                .size(11.5)
                .color(color::warning()),
        );
    }
}

/// Estilo da camada Entrada: forma, cantos e borda (a cor da borda é `fill`).
fn input_style(ui: &mut Ui, layer: &mut OverlayLayer) {
    grid(ui, "composer-estilo-entrada", |ui| {
        field_label(ui, "Forma");
        ComboBox::from_id_salt("composer-forma-entrada")
            .height(400.0)
            .selected_text(layer.shape.label())
            .show_ui(ui, |ui| {
                for s in Shape::ALL {
                    ui.selectable_value(&mut layer.shape, s, s.label());
                }
            });
        ui.end_row();
        if layer.shape == Shape::Rounded {
            field_label(ui, "Cantos");
            ui.add(
                DragValue::new(&mut layer.radius)
                    .range(0.0..=50.0)
                    .speed(0.05)
                    .max_decimals(1)
                    .virgula()
                    .suffix(" % da altura"),
            );
            ui.end_row();
        }
        field_label(ui, "Borda");
        ui.add(
            DragValue::new(&mut layer.border)
                .range(0.0..=5.0)
                .speed(0.02)
                .max_decimals(2)
                .virgula()
                .suffix(" % da altura"),
        );
        ui.end_row();
        if layer.border > 0.0 {
            let fill = layer.fill.get_or_insert([0xFF, 0xFF, 0xFF, 0xFF]);
            color_row(ui, "Cor da borda", fill);
        }
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new("Elipse com a mesma largura e altura em pixels vira um círculo.")
            .size(11.5)
            .color(color::text_dim()),
    );
}

fn animation_tab(ui: &mut Ui, layer: &mut OverlayLayer) {
    if layer.kind == LayerKind::Text {
        running_text(ui, layer);
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
    }
    grid(ui, "composer-animacao", |ui| {
        for (label, value, id) in [
            ("Entrada", &mut layer.anim_in, "composer-anim-in"),
            ("Saída", &mut layer.anim_out, "composer-anim-out"),
        ] {
            field_label(ui, label);
            ComboBox::from_id_salt(id)
                .width(190.0)
                .selected_text(value.label())
                .show_ui(ui, |ui| {
                    for a in Animation::ALL {
                        ui.selectable_value(value, a, a.label());
                    }
                });
            ui.end_row();
        }
        field_label(ui, "Duração");
        ui.add(
            DragValue::new(&mut layer.anim_ms)
                .range(0..=5000)
                .speed(10)
                .suffix(" ms"),
        );
        ui.end_row();
        field_label(ui, "Atraso");
        ui.add(
            DragValue::new(&mut layer.delay_ms)
                .range(0..=5000)
                .speed(10)
                .suffix(" ms"),
        );
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.label(
        RichText::new(
            "O atraso escalona a entrada das camadas (ex.: o fundo entra e o nome vem 150 ms depois). \
             Para ver, use \"Tocar animação\" embaixo da tela (com \"Repetir\", ajuste aqui e \
             veja na hora).",
        )
        .size(11.5)
        .color(color::text_dim()),
    );
}

/// Texto correndo (letreiro): o texto atravessa a camada e começa de novo.
fn running_text(ui: &mut Ui, layer: &mut OverlayLayer) {
    grid(ui, "composer-texto-correndo", |ui| {
        field_label(ui, "Texto correndo");
        ComboBox::from_id_salt("composer-rolagem")
            .width(190.0)
            .selected_text(layer.scroll.label())
            .show_ui(ui, |ui| {
                for d in ScrollDirection::ALL {
                    ui.selectable_value(&mut layer.scroll, d, d.label());
                }
            });
        ui.end_row();
        if layer.scroll != ScrollDirection::Static {
            field_label(ui, "Velocidade");
            ui.add(
                DragValue::new(&mut layer.scroll_speed)
                    .range(10.0..=1000.0)
                    .suffix(" px/s"),
            );
            ui.end_row();
            field_label(ui, "Espaço entre voltas");
            ui.add(
                DragValue::new(&mut layer.scroll_gap)
                    .range(0.0..=1000.0)
                    .suffix(" px"),
            );
            ui.end_row();
        }
    });
    ui.add_space(4.0);
    ui.label(
        RichText::new(
            "O texto atravessa a camada e começa de novo, sem parar, enquanto o título \
             estiver no ar (letreiro). Estique a camada na largura da tela e ligue o \
             fundo (aba Estilo) para virar uma faixa.",
        )
        .size(11.5)
        .color(color::text_dim()),
    );
}
