//! Composer: cria e edita modelos de overlay (camadas de texto, caixa, imagem e
//! relógio), com a tela desenhada pelo mesmo renderizador que vai ao ar.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

use egui::{
    Align, Align2, ComboBox, CornerRadius, DragValue, Layout, Pos2, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use sintonia_engine::core::overlay::{
    Animation, FontFamily, LayerKind, OverlayLayer, OverlayModel, OverlaySettings, ScrollDirection,
    Shape, TextAlign,
};

use super::{from_color32, to_color32};
use crate::app::SintoniaApp;
use crate::dialogs::{field_label, primary_button, section};
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{checkbox, icon_button};

const LIST_W: f32 = 200.0;
const INSPECTOR_W: f32 = 360.0;
const HANDLE: f32 = 9.0;

/// Formatos de relógio prontos (o operador pode digitar outro).
const CLOCK_FORMATS: [(&str, &str); 5] = [
    ("%H:%M", "Hora (14:05)"),
    ("%H:%M:%S", "Hora com segundos"),
    ("%d/%m/%Y", "Data (01/12/2026)"),
    ("%d/%m %H:%M", "Data e hora"),
    ("%A", "Dia da semana (em inglês)"),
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

#[derive(Debug, Clone, Copy)]
struct Drag {
    layer: u32,
    resize: bool,
    start: Pos2,
    orig: [f32; 4],
}

/// Estado da janela do Composer.
#[derive(Debug, Default)]
pub(crate) struct ComposerState {
    model: Option<u32>,
    layer: Option<u32>,
    tab: Tab,
    /// Último desenho pedido (só pede de novo quando o modelo muda).
    sent: Option<u64>,
    drag: Option<Drag>,
    confirm_delete: bool,
}

impl ComposerState {
    pub(crate) fn select_model(&mut self, id: Option<u32>) {
        self.model = id;
        self.layer = None;
        self.sent = None;
        self.drag = None;
        self.confirm_delete = false;
    }
}

enum LayerAction {
    Select(u32),
    ToggleVisible(usize),
    Up(usize),
    Down(usize),
    Delete(usize),
}

fn kind_icon(kind: LayerKind) -> Icon {
    match kind {
        LayerKind::Text => Icon::TextT,
        LayerKind::Image => Icon::Image,
        LayerKind::Box => Icon::Square,
        LayerKind::Clock => Icon::Clock,
    }
}

fn model_key(model: &OverlayModel, values: &HashMap<String, String>) -> u64 {
    let sorted: BTreeMap<&String, &String> = values.iter().collect();
    let mut h = DefaultHasher::new();
    format!("{model:?}").hash(&mut h);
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
        // Imagem escolhida na janela do sistema.
        if let Some(path) = self
            .overlay
            .picker
            .take()
            .and_then(|p| p.into_iter().next())
            && let Some(layer) = self.composer_layer_mut(&mut draft)
        {
            layer.image = Some(path);
        }
        if self
            .overlay
            .composer
            .model
            .is_none_or(|id| draft.model(id).is_none())
        {
            let first = draft.models.first().map(|m| m.id);
            self.overlay.composer.select_model(first);
        }

        let mut open = true;
        let mut save = false;
        egui::Window::new(
            RichText::new("Composer")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-composer"))
        .default_size([1260.0, 720.0])
        .min_size([1000.0, 580.0])
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .resizable(true)
        .collapsible(false)
        .open(&mut open)
        .show(ctx, |ui| {
            let h = ui.available_height().max(500.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(LIST_W, h), Layout::top_down(Align::Min), |ui| {
                    self.composer_models(ui, &mut draft);
                });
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
        self.overlay.draft = Some(draft);
        if save {
            self.save_overlay_draft(true);
        }
        if !open {
            self.overlay.composer_open = false;
        }
        self.composer_render_request();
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

    /// Valores para desenhar no Composer: o próprio `{campo}`, para ver onde fica.
    fn composer_values(model: &OverlayModel) -> HashMap<String, String> {
        model
            .fields()
            .into_iter()
            .map(|f| {
                let v = format!("{{{f}}}");
                (f, v)
            })
            .collect()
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
        let values = Self::composer_values(&model);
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
        let list_h = (ui.available_height() - 110.0).max(80.0);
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
                    egui::Button::new("Duplicar").min_size(vec2(w, 28.0)),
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

    /// Centro: nome do modelo, botões de camada, a tela e o rodapé (Salvar).
    /// Retorna verdadeiro se clicou em Salvar.
    fn composer_center(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) -> bool {
        let mut save = false;
        let Some(model) = self.composer_model_mut(draft) else {
            ui.add_space(40.0);
            ui.label(RichText::new("Crie um modelo para começar.").color(color::text_dim()));
            return false;
        };
        ui.horizontal(|ui| {
            field_label(ui, "Nome");
            ui.add(egui::TextEdit::singleline(&mut model.name).desired_width(220.0));
            field_label(ui, "Grupo");
            ui.add(
                egui::TextEdit::singleline(&mut model.group)
                    .desired_width(120.0)
                    .hint_text("ex.: Jornalismo"),
            );
        });
        ui.add_space(6.0);
        let mut add = None;
        ui.horizontal(|ui| {
            section(ui, "ADICIONAR");
            for kind in LayerKind::ALL {
                let text = format!("+ {}", kind.label());
                if ui
                    .add(egui::Button::new(text).min_size(vec2(84.0, 26.0)))
                    .clicked()
                {
                    add = Some(kind);
                }
            }
        });
        if let Some(kind) = add {
            let id = model.next_layer_id();
            model.layers.push(OverlayLayer::new(id, kind));
            self.overlay.composer.layer = Some(id);
            self.overlay.composer.tab = if kind == LayerKind::Box {
                Tab::Style
            } else {
                Tab::Content
            };
        }
        ui.add_space(6.0);

        // ---- tela 16:9
        let format = self.engine.format();
        let aspect = format.width as f32 / format.height.max(1) as f32;
        let avail = vec2(
            ui.available_width(),
            (ui.available_height() - 56.0).max(160.0),
        );
        let size = if avail.x / avail.y > aspect {
            vec2(avail.y * aspect, avail.y)
        } else {
            vec2(avail.x, avail.x / aspect)
        };
        let (canvas, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let painter = ui.painter_at(canvas);
        painter.rect_filled(canvas, CornerRadius::ZERO, color::stage());
        if let Some(tex) = self.textures.composer() {
            painter.image(
                tex.id(),
                canvas,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        let to_screen = |l: &OverlayLayer| {
            Rect::from_min_size(
                canvas.min + vec2(l.x / 100.0 * canvas.width(), l.y / 100.0 * canvas.height()),
                vec2(
                    l.width / 100.0 * canvas.width(),
                    l.height / 100.0 * canvas.height(),
                ),
            )
        };
        let selected = self.overlay.composer.layer;
        for l in model.layers.iter().filter(|l| l.visible) {
            let r = to_screen(l);
            if Some(l.id) == selected {
                painter.rect_stroke(
                    r,
                    CornerRadius::ZERO,
                    Stroke::new(1.5, color::program()),
                    StrokeKind::Outside,
                );
                painter.rect_filled(
                    Rect::from_center_size(r.max, egui::Vec2::splat(HANDLE)),
                    CornerRadius::same(2),
                    color::program(),
                );
            } else {
                painter.rect_stroke(
                    r,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, color::guide()),
                    StrokeKind::Outside,
                );
            }
        }
        // Clique seleciona; arrastar move; o quadradinho do canto redimensiona.
        let hit = |layers: &[OverlayLayer], p: Pos2| {
            layers
                .iter()
                .rev()
                .filter(|l| l.visible)
                .find(|l| to_screen(l).expand(2.0).contains(p))
                .map(|l| l.id)
        };
        if response.drag_started()
            && let Some(p) = response.interact_pointer_pos()
        {
            let on_handle = selected
                .and_then(|id| model.layers.iter().find(|l| l.id == id))
                .is_some_and(|l| {
                    Rect::from_center_size(to_screen(l).max, egui::Vec2::splat(HANDLE + 6.0))
                        .contains(p)
                });
            let target = if on_handle {
                selected
            } else {
                hit(&model.layers, p)
            };
            if let Some(id) = target
                && let Some(l) = model.layers.iter().find(|l| l.id == id)
            {
                self.overlay.composer.layer = Some(id);
                self.overlay.composer.drag = Some(Drag {
                    layer: id,
                    resize: on_handle,
                    start: p,
                    orig: [l.x, l.y, l.width, l.height],
                });
            }
        }
        if let Some(d) = self.overlay.composer.drag
            && let Some(p) = response.interact_pointer_pos()
            && let Some(l) = model.layers.iter_mut().find(|l| l.id == d.layer)
        {
            let dx = (p.x - d.start.x) / canvas.width() * 100.0;
            let dy = (p.y - d.start.y) / canvas.height() * 100.0;
            let round = |v: f32| (v * 10.0).round() / 10.0;
            if d.resize {
                l.width = round((d.orig[2] + dx).max(1.0));
                l.height = round((d.orig[3] + dy).max(1.0));
            } else {
                l.x = round((d.orig[0] + dx).clamp(-50.0, 150.0));
                l.y = round((d.orig[1] + dy).clamp(-50.0, 150.0));
            }
        }
        if response.drag_stopped() {
            self.overlay.composer.drag = None;
        }
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.overlay.composer.layer = hit(&model.layers, p);
        }
        response
            .on_hover_text("Clique para escolher uma camada • arraste para mover • canto: tamanho");

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Use {campo} nos textos (ex.: {nome}): o texto de cada título feito com este modelo é editado no Editor de título.")
                    .size(11.5)
                    .color(color::text_dim()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.overlay.dirty { "Salvar" } else { "Salvo" };
                if primary_button(ui, label).clicked() {
                    save = true;
                }
            });
        });
        save
    }

    /// Direita: lista de camadas e o inspetor da camada escolhida.
    fn composer_inspector(&mut self, ui: &mut Ui, draft: &mut OverlaySettings) {
        let Some(model) = self.composer_model_mut(draft) else {
            return;
        };
        section(ui, "CAMADAS (A DE CIMA APARECE NA FRENTE)");
        ui.add_space(4.0);
        let mut action = None;
        let n = model.layers.len();
        ScrollArea::vertical()
            .id_salt("composer-camadas")
            .max_height(170.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (idx, l) in model.layers.iter().enumerate().rev() {
                    let selected = self.overlay.composer.layer == Some(l.id);
                    ui.horizontal(|ui| {
                        let name_w = ui.available_width() - if selected { 118.0 } else { 36.0 };
                        let row = ui.allocate_ui(vec2(name_w.max(60.0), 28.0), |ui| {
                            super::list_row(
                                ui,
                                selected,
                                Some(kind_icon(l.kind)),
                                &l.name,
                                "",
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
                        if selected {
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
                            if icon_button(ui, Icon::Trash, "Excluir camada", None).clicked() {
                                action = Some(LayerAction::Delete(idx));
                            }
                        }
                    });
                }
            });
        match action {
            Some(LayerAction::Select(id)) => self.overlay.composer.layer = Some(id),
            Some(LayerAction::ToggleVisible(i)) => {
                if let Some(l) = model.layers.get_mut(i) {
                    l.visible = !l.visible;
                }
            }
            Some(LayerAction::Up(i)) => model.layers.swap(i, i + 1),
            Some(LayerAction::Down(i)) => model.layers.swap(i, i - 1),
            Some(LayerAction::Delete(i)) => {
                model.layers.remove(i);
                self.overlay.composer.layer = None;
            }
            None => {}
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
        ScrollArea::vertical()
            .id_salt("composer-inspetor")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let Some(layer) =
                    layer_id.and_then(|id| model.layers.iter_mut().find(|l| l.id == id))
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
                    Tab::Content => pick_image = content_tab(ui, layer),
                    Tab::Style => style_tab(ui, layer),
                    Tab::Animation => animation_tab(ui, layer),
                }
            });
        if pick_image {
            let ctx = self.egui_ctx.clone();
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

/// Retorna verdadeiro se pediu para escolher uma imagem.
fn content_tab(ui: &mut Ui, layer: &mut OverlayLayer) -> bool {
    let mut pick = false;
    match layer.kind {
        LayerKind::Text => {
            field_label(ui, "Texto");
            ui.add(
                egui::TextEdit::multiline(&mut layer.text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .hint_text("ex.: {nome}"),
            );
            ui.label(
                RichText::new("{campo} é preenchido antes de ir ao ar ou pela fonte de dados.")
                    .size(11.5)
                    .color(color::text_dim()),
            );
            ui.add_space(8.0);
            grid(ui, "composer-letreiro", |ui| {
                field_label(ui, "Letreiro");
                ComboBox::from_id_salt("composer-rolagem")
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
                    field_label(ui, "Espaço");
                    ui.add(
                        DragValue::new(&mut layer.scroll_gap)
                            .range(0.0..=1000.0)
                            .suffix(" px"),
                    );
                    ui.end_row();
                }
            });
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
                RichText::new("A imagem cabe inteira no retângulo, sem distorcer.")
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
                RichText::new("%H hora, %M minuto, %S segundo, %d dia, %m mês, %Y ano.")
                    .size(11.5)
                    .color(color::text_dim()),
            );
        }
        LayerKind::Box => {
            ui.label(
                RichText::new("Caixa colorida: a cor, a forma e os cantos ficam na aba Estilo.")
                    .color(color::text_dim()),
            );
        }
    }
    pick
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

fn style_tab(ui: &mut Ui, layer: &mut OverlayLayer) {
    grid(ui, "composer-estilo", |ui| {
        if matches!(layer.kind, LayerKind::Text | LayerKind::Clock) {
            field_label(ui, "Fonte");
            ComboBox::from_id_salt("composer-fonte")
                .width(170.0)
                .selected_text(layer.font.label())
                .show_ui(ui, |ui| {
                    for f in FontFamily::ALL {
                        ui.selectable_value(&mut layer.font, f, f.label());
                    }
                });
            ui.end_row();
            field_label(ui, "Tamanho");
            ui.add(
                DragValue::new(&mut layer.font_size)
                    .range(0.5..=40.0)
                    .speed(0.05)
                    .max_decimals(1)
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
        let label = if layer.kind == LayerKind::Box {
            "Preenchida"
        } else {
            "Com fundo"
        };
        field_label(ui, "Fundo");
        let mut has_fill = layer.fill.is_some();
        if checkbox(ui, &mut has_fill, label).changed() {
            layer.fill = has_fill.then_some([0x14, 0x16, 0x1A, 0xE6]);
        }
        ui.end_row();
        if let Some(fill) = layer.fill.as_mut() {
            color_row(ui, "Cor do fundo", fill);
            field_label(ui, "Forma");
            ComboBox::from_id_salt("composer-forma")
                .selected_text(layer.shape.label())
                .show_ui(ui, |ui| {
                    for s in Shape::ALL {
                        ui.selectable_value(&mut layer.shape, s, s.label());
                    }
                });
            ui.end_row();
            if layer.shape != Shape::Ellipse {
                field_label(ui, "Cantos");
                ui.add(
                    DragValue::new(&mut layer.radius)
                        .range(0.0..=50.0)
                        .speed(0.05)
                        .max_decimals(1)
                        .suffix(" % da altura"),
                );
                ui.end_row();
            }
        }
    });
}

fn animation_tab(ui: &mut Ui, layer: &mut OverlayLayer) {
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
             Para ver a animação, use o painel Overlay.",
        )
        .size(11.5)
        .color(color::text_dim()),
    );
}
