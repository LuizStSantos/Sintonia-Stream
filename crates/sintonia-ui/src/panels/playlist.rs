//! Janela PlayList (engrenagem ao lado do botão), como no vMix: entradas
//! disponíveis → lista; cada item com tempo, transição e "do início"; Repetir,
//! Limpar overlays, Modo manual; Iniciar, Anterior, Próximo e Parar.

use egui::{Align, ComboBox, DragValue, Layout, RichText, ScrollArea, Ui, vec2};
use sintonia_engine::PlaylistItem;
use sintonia_engine::core::time::format_hms;
use sintonia_engine::core::{InputId, TransitionKind};

use crate::app::SintoniaApp;
use crate::dialogs::{field_label, primary_button, secondary_button, section};
use crate::icons::{Icon, kind_icon};
use crate::overlay::list_row;
use crate::theme::{self, color};
use crate::widgets::{checkbox, icon_button};

const COL_W: f32 = 300.0;
const LIST_H: f32 = 250.0;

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
        .id(egui::Id::unique("janela-playlist"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .collapsible(false)
        .resizable(false)
        .fixed_size([2.0 * COL_W + 80.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    vec2(COL_W, LIST_H + 30.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        self.playlist_available(ui, &mut items);
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(40.0, LIST_H + 30.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.add_space(LIST_H / 2.0);
                        let add =
                            icon_button(ui, Icon::ChevronRight, "Pôr na PlayList", None).clicked();
                        if add && let Some(id) = self.playlist_pick {
                            items.push(PlaylistItem::new(id));
                            self.playlist_sel = Some(items.len() - 1);
                        }
                    },
                );
                ui.allocate_ui_with_layout(
                    vec2(COL_W, LIST_H + 30.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        self.playlist_items(ui, &mut items, status.current);
                    },
                );
            });
            ui.add_space(6.0);
            // Altura fixa: a janela não "pula" ao escolher ou soltar um item.
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 76.0),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_min_height(76.0);
                    self.playlist_item_editor(ui, &mut items);
                },
            );
            crate::dialogs::divider(ui);
            ui.horizontal(|ui| {
                checkbox(ui, &mut options.looping, "Repetir")
                    .on_hover_text("Ao acabar, recomeça do primeiro item");
                ui.add_space(10.0);
                checkbox(
                    ui,
                    &mut options.clear_overlays,
                    "Limpar overlays ao iniciar",
                );
                ui.add_space(10.0);
                checkbox(ui, &mut options.manual, "Modo manual")
                    .on_hover_text("Não avança sozinha: espera o Próximo");
                ui.add_space(10.0);
                checkbox(
                    ui,
                    &mut self.playlist_from_selected,
                    "Começar do item escolhido",
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let text = match (status.current, status.remaining) {
                    (Some(i), Some(r)) => format!(
                        "Tocando {} de {} · próximo em {}",
                        i + 1,
                        status.items.len(),
                        format_hms(r)
                    ),
                    (Some(i), None) => {
                        format!("Tocando {} de {} (manual)", i + 1, status.items.len())
                    }
                    (None, _) => format!("Parada · {} item(ns)", status.items.len()),
                };
                ui.label(RichText::new(text).color(if status.current.is_some() {
                    color::preview()
                } else {
                    color::text_dim()
                }));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let running = status.current.is_some();
                    if running {
                        if secondary_button(ui, "Parar").clicked() {
                            self.engine.playlist_stop();
                        }
                    } else if ui
                        .add_enabled_ui(!items.is_empty(), |ui| primary_button(ui, "Iniciar"))
                        .inner
                        .clicked()
                    {
                        let from = if self.playlist_from_selected {
                            self.playlist_sel.unwrap_or(0)
                        } else {
                            0
                        };
                        self.engine.playlist_start(from);
                    }
                    if ui
                        .add_enabled(
                            !items.is_empty(),
                            egui::Button::new("Próximo").min_size(vec2(96.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.engine.playlist_next();
                    }
                    if ui
                        .add_enabled(
                            !items.is_empty(),
                            egui::Button::new("Anterior").min_size(vec2(96.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.engine.playlist_prev();
                    }
                });
            });
        });
        if items != status.items {
            self.engine.set_playlist_items(items);
        }
        if options != status.options {
            self.engine.set_playlist_options(options);
        }
        self.playlist_open = open;
    }

    /// Coluna "Entradas disponíveis" (duplo clique também põe na lista).
    fn playlist_available(&mut self, ui: &mut Ui, items: &mut Vec<PlaylistItem>) {
        section(ui, "ENTRADAS DISPONÍVEIS");
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("pl-disponiveis")
            .max_height(LIST_H)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for info in &self.snapshot.inputs {
                    let selected = self.playlist_pick == Some(info.id);
                    let label = format!("{} · {}", info.number, info.title);
                    let row = list_row(ui, selected, Some(kind_icon(info.kind)), &label, "", false);
                    if row.clicked() {
                        self.playlist_pick = Some(info.id);
                    }
                    if row.double_clicked() {
                        items.push(PlaylistItem::new(info.id));
                        self.playlist_sel = Some(items.len() - 1);
                    }
                }
            });
    }

    /// Coluna "PlayList": os itens na ordem, o que está no ar em verde.
    fn playlist_items(
        &mut self,
        ui: &mut Ui,
        items: &mut Vec<PlaylistItem>,
        current: Option<usize>,
    ) {
        ui.horizontal(|ui| {
            section(ui, "PLAYLIST");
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
        ScrollArea::vertical()
            .id_salt("pl-itens")
            .max_height(LIST_H)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if items.is_empty() {
                    ui.label(
                        RichText::new(
                            "Escolha uma entrada à esquerda e clique na seta (ou dê duplo clique).",
                        )
                        .color(color::text_dim()),
                    );
                }
                for (i, item) in items.iter().enumerate() {
                    let title = self
                        .input_title(item.input)
                        .unwrap_or_else(|| "entrada fechada".into());
                    let time = if item.duration_secs > 0.0 {
                        format!("{:.0} s", item.duration_secs)
                    } else {
                        "auto".into()
                    };
                    let icon = if current == Some(i) {
                        Icon::Play
                    } else {
                        Icon::More
                    };
                    let row = list_row(
                        ui,
                        self.playlist_sel == Some(i),
                        Some(icon),
                        &format!("{}. {title}", i + 1),
                        &format!("{time} · {}", item.transition.kind.label()),
                        false,
                    );
                    if row.clicked() {
                        self.playlist_sel = Some(i);
                    }
                    if row.double_clicked() {
                        self.engine.playlist_start(i);
                    }
                }
            });
    }

    /// Ajustes do item escolhido.
    fn playlist_item_editor(&mut self, ui: &mut Ui, items: &mut [PlaylistItem]) {
        let Some(item) = self.playlist_sel.and_then(|i| items.get_mut(i)) else {
            ui.label(
                RichText::new("Clique num item da PlayList para ajustar o tempo e a transição.")
                    .size(12.0)
                    .color(color::text_dim()),
            );
            return;
        };
        let title = self.input_title(item.input).unwrap_or_default();
        egui::Frame::new()
            .fill(color::bg())
            .stroke(egui::Stroke::new(1.0, color::border()))
            .corner_radius(8)
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("Item: {title}")).strong());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    field_label(ui, "Tempo no ar");
                    ui.add(
                        DragValue::new(&mut item.duration_secs)
                            .range(0.0..=36_000.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" s"),
                    )
                    .on_hover_text("0 = a duração do vídeo (imagem, câmera ou título: 10 s)");
                    ui.add_space(12.0);
                    field_label(ui, "Transição");
                    ComboBox::from_id_salt("pl-transicao")
                        .width(90.0)
                        .selected_text(item.transition.kind.label())
                        .show_ui(ui, |ui| {
                            for k in TransitionKind::ALL {
                                ui.selectable_value(&mut item.transition.kind, k, k.label());
                            }
                        });
                    ui.add_enabled(
                        item.transition.kind != TransitionKind::Cut,
                        DragValue::new(&mut item.transition.duration_ms)
                            .range(0..=5000)
                            .speed(10)
                            .suffix(" ms"),
                    );
                    ui.add_space(12.0);
                    checkbox(ui, &mut item.from_start, "Do início").on_hover_text(
                        "Vídeo volta ao começo ao entrar (senão continua de onde parou)",
                    );
                });
            });
    }

    /// Entrada escolhida em "Entradas disponíveis" (para a seta).
    pub(crate) fn playlist_pick_valid(&mut self) {
        let alive: Vec<InputId> = self.snapshot.inputs.iter().map(|i| i.id).collect();
        if self.playlist_pick.is_some_and(|id| !alive.contains(&id)) {
            self.playlist_pick = None;
        }
    }
}
