//! Janela PlayList (engrenagem ao lado do botão), como no vMix: várias listas
//! com os nomes que o operador der (escolhe uma e executa); entradas
//! disponíveis → lista; cada item com tempo, transição e "do início"; Repetir,
//! Limpar overlays, Modo manual; Anterior, Iniciar/Parar e Próximo.

use std::time::Duration;

use egui::{
    Align, Align2, ComboBox, CornerRadius, DragValue, Layout, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, pos2, vec2,
};
use sintonia_engine::core::state::{InputInfo, InputKind};
use sintonia_engine::core::time::format_hms;
use sintonia_engine::core::{InputId, TransitionKind};
use sintonia_engine::{PlaylistItem, PlaylistStatus};

use crate::app::SintoniaApp;
use crate::dialogs::field_label;
use crate::icons::{Icon, kind_icon};
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::{CenteredWindow, VirgulaDecimal};
use crate::widgets::{checkbox, icon_button, labeled_button};

const WIN_W: f32 = 860.0;
const LEFT_W: f32 = 300.0;
const LIST_H: f32 = 300.0;
const ROW_H: f32 = 52.0;
const THUMB: egui::Vec2 = egui::Vec2::new(64.0, 36.0);

/// Tempo de um item como a engine calcula (para a barra de progresso): o
/// definido no item ou, no automático, só o trecho do Mark In ao Mark Out.
fn item_total(item: &PlaylistItem, info: Option<&InputInfo>) -> Duration {
    if item.duration_secs > 0.0 {
        return Duration::from_secs_f32(item.duration_secs);
    }
    info.and_then(InputInfo::play_length)
        .filter(|d| !d.is_zero())
        .unwrap_or(Duration::from_secs(10))
}

/// O vídeo tem Mark In ou Mark Out.
fn has_marks(info: Option<&InputInfo>) -> bool {
    info.is_some_and(|i| i.mark_in.is_some() || i.mark_out.is_some())
}

fn short_time(d: Duration) -> String {
    if d.as_secs() < 60 {
        format!("{:.0} s", d.as_secs_f32())
    } else {
        format_hms(d)
    }
}

fn time_label(item: &PlaylistItem, info: Option<&InputInfo>) -> String {
    if item.duration_secs > 0.0 {
        format!("{:.0} s", item.duration_secs)
    } else if has_marks(info)
        && let Some(len) = info.and_then(InputInfo::play_length)
    {
        format!("In/Out · {}", short_time(len))
    } else {
        "Auto".into()
    }
}

fn transition_label(item: &PlaylistItem) -> String {
    if item.transition.kind == TransitionKind::Cut {
        "Cut".into()
    } else {
        format!(
            "{} · {} ms",
            item.transition.kind.label(),
            item.transition.duration_ms
        )
    }
}

fn audio_only(info: &InputInfo) -> bool {
    matches!(info.kind, InputKind::Audio | InputKind::AudioDevice) || !info.has_video
}

impl SintoniaApp {
    pub(crate) fn playlist_window(&mut self, ctx: &egui::Context) {
        if !self.playlist_open {
            return;
        }
        let status = self.engine.playlist();
        let mut items = status.items.clone();
        let mut options = status.options;
        let mut open = true;
        egui::Window::new(
            RichText::new("PlayList")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .centered(
            ctx,
            egui::Id::unique("janela-playlist"),
            ctx.content_rect().center(),
        )
        .collapsible(false)
        .resizable(false)
        .fixed_size([WIN_W, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            self.playlist_lists_bar(ui, &status);
            ui.add_space(10.0);
            self.playlist_status_card(ui, &status);
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(LEFT_W, LIST_H + 26.0),
                    Layout::top_down(Align::Min),
                    |ui| self.playlist_available(ui, &mut items),
                );
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), LIST_H + 26.0),
                    Layout::top_down(Align::Min),
                    |ui| self.playlist_items(ui, &mut items, &status),
                );
            });
            ui.add_space(10.0);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 64.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_height(64.0);
                    self.playlist_item_editor(ui, &mut items);
                },
            );
            crate::dialogs::divider(ui);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                checkbox(ui, &mut options.looping, "Repetir")
                    .on_hover_text("Ao acabar, recomeça do primeiro item");
                checkbox(
                    ui,
                    &mut options.clear_overlays,
                    "Limpar overlays ao iniciar",
                );
                checkbox(ui, &mut options.manual, "Modo manual")
                    .on_hover_text("Não avança sozinha: espera o Próximo");
                checkbox(
                    ui,
                    &mut self.playlist_from_selected,
                    "Começar do item escolhido",
                );
            });
            ui.add_space(12.0);
            self.playlist_transport(ui, &items, &status);
        });
        if items != status.items {
            self.engine.set_playlist_items(items);
        }
        if options != status.options {
            self.engine.set_playlist_options(options);
        }
        self.playlist_open = open;
    }

    /// Barra das listas: escolher, Nova, Renomear, Duplicar, Excluir e qual toca.
    fn playlist_lists_bar(&mut self, ui: &mut Ui, status: &PlaylistStatus) {
        let selected = status.selected;
        let size = vec2(108.0, 30.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(name) = self.playlist_rename.as_mut() {
                // Renomeando: campo no lugar da lista.
                let edit = ui.add(
                    egui::TextEdit::singleline(name)
                        .desired_width(260.0)
                        .char_limit(60)
                        .hint_text("nome da PlayList"),
                );
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                let ok = labeled_button(
                    ui,
                    Some(Icon::Check),
                    "OK",
                    vec2(70.0, 30.0),
                    Some(color::info()),
                    true,
                )
                .clicked()
                    || enter;
                let cancel = labeled_button(ui, None, "Cancelar", vec2(90.0, 30.0), None, true)
                    .clicked()
                    || esc;
                if ok {
                    let new = name.clone();
                    match self.engine.playlist_rename(selected, &new) {
                        Ok(()) => self.playlist_rename = None,
                        Err(e) => self.toasts.error(format!("Renomear: {e}")),
                    }
                } else if cancel {
                    self.playlist_rename = None;
                }
                return;
            }
            let label = |i: usize, name: &str| {
                if status.playing == Some(i) {
                    format!("{name}  · tocando")
                } else {
                    name.to_owned()
                }
            };
            let mut pick = selected;
            ComboBox::from_id_salt("playlist-escolhida")
                .width(260.0)
                .selected_text(
                    RichText::new(label(
                        selected,
                        status.lists.get(selected).map_or("", String::as_str),
                    ))
                    .font(theme::forte(13.5)),
                )
                .show_ui(ui, |ui| {
                    for (i, name) in status.lists.iter().enumerate() {
                        ui.selectable_value(&mut pick, i, label(i, name));
                    }
                });
            if pick != selected {
                self.engine.playlist_select(pick);
                self.playlist_sel = None;
                self.playlist_confirm_delete = false;
            }
            if labeled_button(ui, Some(Icon::Plus), "Nova", size, None, true)
                .on_hover_text("Cria uma PlayList vazia (depois dê o nome em Renomear)")
                .clicked()
            {
                self.engine.playlist_add("");
                self.playlist_sel = None;
                self.playlist_rename = Some(String::new());
            }
            if labeled_button(ui, Some(Icon::TextT), "Renomear", size, None, true).clicked() {
                self.playlist_rename = status.lists.get(selected).cloned();
            }
            if labeled_button(ui, Some(Icon::Copy), "Duplicar", size, None, true).clicked() {
                self.engine.playlist_duplicate(selected);
            }
            let (text, fill) = if self.playlist_confirm_delete {
                ("Confirmar", Some(color::program()))
            } else {
                ("Excluir", None)
            };
            if labeled_button(ui, Some(Icon::Trash), text, size, fill, true)
                .on_hover_text("Exclui esta PlayList (clique de novo para confirmar)")
                .clicked()
            {
                if self.playlist_confirm_delete {
                    self.engine.playlist_remove(selected);
                    self.playlist_sel = None;
                    self.playlist_confirm_delete = false;
                } else {
                    self.playlist_confirm_delete = true;
                }
            }
        });
    }

    /// Cartão do alto: estado, item no ar, próximo e o tempo do item.
    fn playlist_status_card(&mut self, ui: &mut Ui, status: &PlaylistStatus) {
        kit::card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                match status.current {
                    Some(_) if status.options.manual => {
                        kit::status_pill(ui, "MANUAL", color::warning(), false);
                    }
                    Some(_) => {
                        kit::status_pill(ui, "TOCANDO", color::preview(), true);
                    }
                    None => {
                        kit::status_pill(ui, "PARADA", color::text_dim(), false);
                    }
                }
                ui.add_space(6.0);
                let n = status.items.len();
                let (now, next) = match status.current {
                    Some(i) => {
                        let now = status
                            .items
                            .get(i)
                            .and_then(|it| self.input_title(it.input))
                            .unwrap_or_default();
                        let next = status
                            .items
                            .get((i + 1) % n.max(1))
                            .filter(|_| i + 1 < n || status.options.looping)
                            .and_then(|it| self.input_title(it.input));
                        (format!("Item {} de {n} · {now}", i + 1), next)
                    }
                    None => (
                        format!("{} na lista", crate::widgets::plural(n, "item", "itens")),
                        None,
                    ),
                };
                ui.add(egui::Label::new(RichText::new(now).font(theme::forte(13.5))).truncate());
                // Outra lista tocando: mostra qual e deixa parar daqui.
                if let Some(p) = status.playing.filter(|p| *p != status.selected) {
                    let name = status.lists.get(p).cloned().unwrap_or_default();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if labeled_button(
                            ui,
                            Some(Icon::Stop),
                            "Parar",
                            vec2(84.0, 26.0),
                            None,
                            true,
                        )
                        .on_hover_text("Parar a PlayList que está tocando")
                        .clicked()
                        {
                            self.engine.playlist_stop();
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Tocando agora: {name}"))
                                    .color(color::preview()),
                            )
                            .truncate(),
                        );
                    });
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(r) = status.remaining {
                        ui.label(
                            RichText::new(format_hms(r))
                                .monospace()
                                .size(15.0)
                                .color(color::preview()),
                        );
                    }
                    if let Some(next) = next {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("próximo: {next}")).color(color::text_dim()),
                            )
                            .truncate(),
                        );
                    }
                });
            });
            // Barra do tempo do item no ar.
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
            let fraction = match (status.current, status.remaining) {
                (Some(i), Some(r)) => status.items.get(i).map_or(0.0, |it| {
                    let info = self.snapshot.inputs.iter().find(|x| x.id == it.input);
                    let total = item_total(it, info).as_secs_f32().max(0.1);
                    1.0 - r.as_secs_f32() / total
                }),
                (Some(_), None) => 1.0,
                _ => 0.0,
            };
            kit::progress(ui.painter(), rect, fraction, color::preview());
        });
    }

    /// Coluna "Entradas": miniatura, nome e "+" para pôr na lista.
    fn playlist_available(&mut self, ui: &mut Ui, items: &mut Vec<PlaylistItem>) {
        kit::column_header(ui, "ENTRADAS", Some(self.snapshot.inputs.len()));
        ui.add_space(6.0);
        let inputs = self.snapshot.inputs.clone();
        ScrollArea::vertical()
            .id_salt("pl-disponiveis")
            .max_height(LIST_H)
            .min_scrolled_height(LIST_H)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if inputs.is_empty() {
                    kit::empty_state(
                        ui,
                        Icon::Plus,
                        "Nenhuma entrada",
                        "Adicione entradas para montar a PlayList.",
                    );
                }
                for info in &inputs {
                    let (rect, row) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
                    let add_rect = Rect::from_center_size(
                        pos2(rect.max.x - 20.0, rect.center().y),
                        vec2(28.0, 28.0),
                    );
                    let add = ui.interact(
                        add_rect,
                        ui.scope_id().with(("pl-add", info.id.raw())),
                        Sense::click(),
                    );
                    let hovered = row.hovered() || add.hovered();
                    let painter = ui.painter_at(rect);
                    if hovered {
                        painter.rect_filled(rect, CornerRadius::same(8), color::button_hover());
                    }
                    let thumb = Rect::from_min_size(
                        pos2(rect.min.x + 6.0, rect.center().y - 16.0),
                        vec2(56.0, 32.0),
                    );
                    let tex = if audio_only(info) {
                        None
                    } else {
                        self.textures.thumb(info.id)
                    };
                    kit::video_thumb(ui, thumb, tex, None, kind_icon(info.kind));
                    crate::widgets::paint_fit_text(
                        &painter,
                        pos2(thumb.max.x + 10.0, rect.center().y - 8.0),
                        Align2::LEFT_CENTER,
                        format!("{} · {}", info.number, info.title),
                        egui::FontId::proportional(13.0),
                        color::text(),
                        rect.max.x - thumb.max.x - 50.0,
                    );
                    painter.text(
                        pos2(thumb.max.x + 10.0, rect.center().y + 9.0),
                        Align2::LEFT_CENTER,
                        info.kind.label(),
                        egui::FontId::proportional(11.0),
                        color::text_dim(),
                    );
                    // Botão "+" (aparece forte no hover).
                    let tone = if add.hovered() {
                        color::preview()
                    } else if hovered {
                        color::text()
                    } else {
                        color::text_faint()
                    };
                    painter.circle_stroke(add_rect.center(), 11.0, Stroke::new(1.2, tone));
                    Icon::Plus.paint(
                        &painter,
                        Rect::from_center_size(add_rect.center(), vec2(12.0, 12.0)),
                        tone,
                    );
                    if add.on_hover_text("Pôr no fim da PlayList").clicked() || row.double_clicked()
                    {
                        items.push(PlaylistItem::new(info.id));
                        self.playlist_sel = Some(items.len() - 1);
                    }
                }
            });
    }

    /// Coluna "PlayList": itens na ordem, o que está no ar em verde com o tempo.
    fn playlist_items(
        &mut self,
        ui: &mut Ui,
        items: &mut Vec<PlaylistItem>,
        status: &PlaylistStatus,
    ) {
        ui.horizontal(|ui| {
            kit::column_header(ui, "PLAYLIST", Some(items.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let Some(sel) = self.playlist_sel.filter(|i| *i < items.len()) else {
                    return;
                };
                if icon_button(ui, Icon::Trash, "Tirar da lista", None).clicked() {
                    items.remove(sel);
                    self.playlist_sel = None;
                    return;
                }
                if icon_button(ui, Icon::ChevronDown, "Descer", None).clicked()
                    && sel + 1 < items.len()
                {
                    items.swap(sel, sel + 1);
                    self.playlist_sel = Some(sel + 1);
                }
                if icon_button(ui, Icon::ChevronUp, "Subir", None).clicked() && sel > 0 {
                    items.swap(sel, sel - 1);
                    self.playlist_sel = Some(sel - 1);
                }
            });
        });
        ui.add_space(6.0);
        let frame = egui::Frame::new()
            .fill(color::bg())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(kit::CARD_RADIUS)
            .inner_margin(egui::Margin::same(6));
        frame.show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("pl-itens")
                .max_height(LIST_H - 14.0)
                .min_scrolled_height(LIST_H - 14.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if items.is_empty() {
                        // No meio da caixa (altura da lista menos as margens).
                        kit::empty_state_in(
                            ui,
                            LIST_H - 14.0,
                            Icon::Film,
                            "A PlayList está vazia",
                            "Clique no + de uma entrada à esquerda (ou dê duplo clique nela).",
                        );
                    }
                    for (i, item) in items.iter().enumerate() {
                        self.playlist_row(ui, i, item, status);
                    }
                });
        });
    }

    /// Uma linha da PlayList: número, miniatura, nome e etiquetas.
    fn playlist_row(
        &mut self,
        ui: &mut Ui,
        i: usize,
        item: &PlaylistItem,
        status: &PlaylistStatus,
    ) {
        let info = self
            .snapshot
            .inputs
            .iter()
            .find(|x| x.id == item.input)
            .cloned();
        let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let current = status.current == Some(i);
        let selected = self.playlist_sel == Some(i);
        let painter = ui.painter_at(rect.expand(1.0));
        let fill = if current {
            color::preview().gamma_multiply(0.12)
        } else if row.hovered() {
            color::button_hover()
        } else {
            egui::Color32::TRANSPARENT
        };
        painter.rect_filled(rect, CornerRadius::same(8), fill);
        if selected {
            painter.rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.5, color::selected()),
                StrokeKind::Inside,
            );
        }
        if current {
            painter.rect_filled(
                Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(4.0, rect.height() - 12.0)),
                CornerRadius::same(2),
                color::preview(),
            );
        }
        let badge_fill = if current {
            color::preview()
        } else {
            color::panel_2()
        };
        let badge_fg = if current {
            color::on_color()
        } else {
            color::text_dim()
        };
        kit::number_badge(
            &painter,
            pos2(rect.min.x + 22.0, rect.center().y),
            i + 1,
            badge_fill,
            badge_fg,
        );
        let thumb = Rect::from_min_size(
            pos2(rect.min.x + 42.0, rect.center().y - THUMB.y / 2.0),
            THUMB,
        );
        let (tex, icon) = match &info {
            Some(inf) if !audio_only(inf) => (self.textures.thumb(inf.id), kind_icon(inf.kind)),
            Some(inf) => (None, kind_icon(inf.kind)),
            None => (None, Icon::Close),
        };
        kit::video_thumb(ui, thumb, tex, current.then(color::preview), icon);
        let title = info.as_ref().map_or_else(
            || "entrada fechada".to_owned(),
            |inf| format!("{} · {}", inf.number, inf.title),
        );
        let x = thumb.max.x + 12.0;
        crate::widgets::paint_fit_text(
            &painter,
            pos2(x, rect.min.y + 16.0),
            Align2::LEFT_CENTER,
            title,
            theme::forte(13.0),
            color::text(),
            rect.max.x - x - 10.0,
        );
        // Etiquetas: tempo, transição, do início.
        let y = rect.min.y + 36.0;
        let mut cx = x;
        let time_tone = if item.duration_secs > 0.0 || has_marks(info.as_ref()) {
            color::info()
        } else {
            color::text_dim()
        };
        cx = kit::paint_chip(
            &painter,
            pos2(cx, y),
            &time_label(item, info.as_ref()),
            time_tone,
        )
        .max
        .x + 6.0;
        cx = kit::paint_chip(
            &painter,
            pos2(cx, y),
            &transition_label(item),
            color::text_dim(),
        )
        .max
        .x + 6.0;
        if item.from_start && info.as_ref().is_some_and(|inf| inf.kind.has_timeline()) {
            let start = if info.as_ref().is_some_and(|inf| inf.mark_in.is_some()) {
                "do Mark In"
            } else {
                "do início"
            };
            kit::paint_chip(&painter, pos2(cx, y), start, color::text_dim());
        }
        // Tempo restante do item no ar.
        if current && let Some(r) = status.remaining {
            painter.text(
                pos2(rect.max.x - 12.0, rect.min.y + 16.0),
                Align2::RIGHT_CENTER,
                format!("-{}", format_hms(r)),
                egui::FontId::monospace(12.0),
                color::preview(),
            );
            let total = item_total(item, info.as_ref()).as_secs_f32().max(0.1);
            let bar = Rect::from_min_max(
                pos2(thumb.min.x, rect.max.y - 5.0),
                pos2(rect.max.x - 10.0, rect.max.y - 2.0),
            );
            kit::progress(
                &painter,
                bar,
                1.0 - r.as_secs_f32() / total,
                color::preview(),
            );
        }
        let row = row.on_hover_text("Clique: ajustar · duplo clique: tocar a partir daqui");
        if row.clicked() {
            self.playlist_sel = Some(i);
        }
        if row.double_clicked() {
            self.engine.playlist_start(i);
        }
    }

    /// Ajustes do item escolhido.
    fn playlist_item_editor(&mut self, ui: &mut Ui, items: &mut [PlaylistItem]) {
        let Some(sel) = self.playlist_sel.filter(|i| *i < items.len()) else {
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(
                        "Escolha um item da PlayList para ajustar o tempo e a transição.",
                    )
                    .size(12.5)
                    .color(color::text_faint()),
                );
            });
            return;
        };
        let title = self.input_title(items[sel].input).unwrap_or_default();
        let item = &mut items[sel];
        kit::card(false).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(format!("Item {}", sel + 1)).font(theme::forte(13.0)));
                ui.add(egui::Label::new(RichText::new(title).color(color::text_dim())).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    checkbox(ui, &mut item.from_start, "Do início").on_hover_text(
                        "Vídeo volta ao começo (ou ao Mark In) ao entrar; senão continua de onde parou",
                    );
                    ui.add_space(10.0);
                    ui.add_enabled(
                        item.transition.kind != TransitionKind::Cut,
                        DragValue::new(&mut item.transition.duration_ms)
                            .range(0..=5000)
                            .speed(10)
                            .suffix(" ms"),
                    );
                    ComboBox::from_id_salt("pl-transicao")
                        .width(90.0)
                        .selected_text(item.transition.kind.label())
                        .show_ui(ui, |ui| {
                            for k in TransitionKind::ALL {
                                ui.selectable_value(&mut item.transition.kind, k, k.label());
                            }
                        });
                    field_label(ui, "Transição");
                    ui.add_space(10.0);
                    ui.add(
                        DragValue::new(&mut item.duration_secs)
                            .range(0.0..=36_000.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .virgula()
                            .suffix(" s"),
                    )
                    .on_hover_text(
                        "0 = a duração do vídeo, só do Mark In ao Mark Out se marcados \
                         (imagem, câmera ou título: 10 s)",
                    );
                    field_label(ui, "Tempo no ar");
                });
            });
        });
    }

    /// Anterior · Iniciar/Parar · Próximo.
    fn playlist_transport(&mut self, ui: &mut Ui, items: &[PlaylistItem], status: &PlaylistStatus) {
        let any = !items.is_empty();
        let running = status.current.is_some();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 16.0) / 3.0;
            let size = vec2(w, 38.0);
            let empty = "A PlayList está vazia: adicione itens pelo + das entradas, à esquerda.";
            if labeled_button(ui, Some(Icon::SkipBack), "Anterior", size, None, any)
                .on_disabled_hover_text(empty)
                .clicked()
            {
                self.engine.playlist_prev();
            }
            let (icon, label, fill) = if running {
                (Icon::Stop, "Parar", Some(color::program()))
            } else {
                (Icon::Play, "Iniciar", any.then(color::preview))
            };
            if labeled_button(ui, Some(icon), label, size, fill, any)
                .on_disabled_hover_text(empty)
                .clicked()
            {
                if running {
                    self.engine.playlist_stop();
                } else {
                    let from = if self.playlist_from_selected {
                        self.playlist_sel.unwrap_or(0)
                    } else {
                        0
                    };
                    self.engine.playlist_start(from);
                }
            }
            if labeled_button(ui, Some(Icon::ChevronRight), "Próximo", size, None, any)
                .on_disabled_hover_text(empty)
                .clicked()
            {
                self.engine.playlist_next();
            }
        });
    }

    /// Esquece a entrada escolhida se ela foi fechada.
    pub(crate) fn playlist_pick_valid(&mut self) {
        let alive: Vec<InputId> = self.snapshot.inputs.iter().map(|i| i.id).collect();
        if self.playlist_pick.is_some_and(|id| !alive.contains(&id)) {
            self.playlist_pick = None;
        }
    }
}
