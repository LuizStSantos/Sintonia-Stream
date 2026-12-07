//! Categorias de entradas (como no vMix): à esquerda das entradas, "Todas", as
//! 6 cores e a busca pelo nome. Clique numa cor mostra só aquelas entradas;
//! arrastar a miniatura de uma entrada para a cor põe a entrada nela; o botão
//! direito renomeia a categoria.

use egui::{CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::InputId;
use sintonia_engine::core::category::{CATEGORY_COLORS, CATEGORY_COUNT};
use sintonia_engine::core::state::InputInfo;

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::color;

/// Largura da coluna de categorias.
pub(crate) const STRIP_W: f32 = 34.0;

/// Filtro da área de entradas.
#[derive(Debug, Default)]
pub(crate) struct InputFilter {
    /// Categoria mostrada (`None` = todas).
    pub category: Option<u8>,
    /// Busca pelo nome (aberta quando `Some`).
    pub search: Option<String>,
    /// A busca acabou de abrir (o campo pega o foco).
    search_focus: bool,
    /// Categoria sendo renomeada: (categoria, texto).
    renaming: Option<(u8, String)>,
}

impl InputFilter {
    /// A entrada aparece com o filtro atual?
    pub(crate) fn shows(&self, info: &InputInfo) -> bool {
        let in_category = self.category.is_none_or(|c| info.category == Some(c));
        let found = self.search.as_deref().is_none_or(|q| {
            let q = q.trim().to_lowercase();
            q.is_empty() || info.title.to_lowercase().contains(&q) || info.number.to_string() == q
        });
        in_category && found
    }
}

impl SintoniaApp {
    /// Coluna à esquerda das entradas: Todas, as 6 cores e a busca.
    pub(crate) fn category_strip(&mut self, ui: &mut Ui) {
        let counts: Vec<usize> = (0..CATEGORY_COUNT)
            .map(|c| {
                self.snapshot
                    .inputs
                    .iter()
                    .filter(|i| i.category == Some(c as u8))
                    .count()
            })
            .collect();
        let total = self.snapshot.inputs.len();
        let names = self.engine.categories();
        let dragging = egui::DragAndDrop::payload::<InputId>(ui.ctx()).map(|p| *p);
        let x = ui.max_rect().min.x + 2.0;
        let w = STRIP_W - 8.0;
        // 8 botões (Todas, 6 cores, busca) que se ajustam à altura da área.
        let gap = 4.0;
        let h = ((ui.max_rect().height() - 4.0 - gap * 7.0) / 8.0).clamp(16.0, 30.0);
        let mut y = ui.max_rect().min.y + 2.0;
        let mut next = |_: f32| {
            let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
            y += h + gap;
            r
        };

        // Todas.
        let all = next(30.0);
        let selected_all = self.input_filter.category.is_none();
        let resp = ui
            .interact(all, ui.scope_id().with("categoria-todas"), Sense::click())
            .on_hover_text(format!("Ver todas as entradas ({total})"));
        paint_strip_button(ui, all, &resp, None, selected_all);
        Icon::Grid.paint(
            ui.painter(),
            all.shrink((h * 0.27).max(4.0)),
            if selected_all {
                color::text()
            } else {
                color::text_dim()
            },
        );
        if resp.clicked() {
            self.input_filter.category = None;
        }

        // As 6 cores.
        for (c, count) in counts.iter().copied().enumerate() {
            let rect = next(30.0);
            let label = names.label(c);
            let selected = self.input_filter.category == Some(c as u8);
            let resp = ui.interact(rect, ui.scope_id().with(("categoria", c)), Sense::click());
            let resp = if dragging.is_some() {
                resp
            } else {
                resp.on_hover_text(format!(
                    "{label} — {count} {}\nClique: mostrar só estas.\nArraste uma entrada \
                     até aqui para pôr nesta categoria.\nBotão direito: renomear.",
                    if count == 1 { "entrada" } else { "entradas" }
                ))
            };
            let fill = color::category(c);
            paint_strip_button(ui, rect, &resp, Some(fill), selected);
            if count > 0 {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    count.to_string(),
                    crate::theme::forte((h * 0.5).clamp(10.0, 12.0)),
                    color::on_color(),
                );
            }
            // Soltar uma entrada aqui: ela entra nesta categoria.
            if dragging.is_some() && resp.contains_pointer() {
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    CornerRadius::same(5),
                    Stroke::new(2.0, color::text()),
                    StrokeKind::Outside,
                );
            }
            if let Some(id) = resp.dnd_release_payload::<InputId>() {
                self.engine.set_input_category(*id, Some(c as u8));
                let title = self.input_label(Some(*id));
                self.toasts.info(format!("{title} → categoria {label}"));
            }
            if resp.clicked() {
                self.input_filter.category = if selected { None } else { Some(c as u8) };
            }
            if resp.secondary_clicked() {
                let current = names.names[c].clone();
                self.input_filter.renaming = Some((c as u8, current));
            }
        }

        // Busca pelo nome.
        let search = next(30.0);
        let open = self.input_filter.search.is_some();
        let resp = ui
            .interact(
                search,
                ui.scope_id().with("categoria-busca"),
                Sense::click(),
            )
            .on_hover_text("Buscar entrada pelo nome (Esc fecha)");
        paint_strip_button(ui, search, &resp, None, open);
        Icon::Search.paint(
            ui.painter(),
            search.shrink((h * 0.22).max(3.0)),
            if open {
                color::text()
            } else {
                color::text_dim()
            },
        );
        if resp.clicked() {
            if open {
                self.input_filter.search = None;
            } else {
                self.input_filter.search = Some(String::new());
                self.input_filter.search_focus = true;
            }
        }

        // Linha da cor escolhida (como no vMix), à direita dos botões.
        let line_color = self
            .input_filter
            .category
            .map_or_else(color::border, |c| color::category(usize::from(c)));
        let r = ui.max_rect();
        ui.painter().line_segment(
            [
                pos2(r.max.x - 2.0, r.min.y + 2.0),
                pos2(r.max.x - 2.0, r.max.y - 2.0),
            ],
            Stroke::new(2.0, line_color),
        );

        self.category_rename_window(ui.ctx());
    }

    /// Campo de busca no alto da área de entradas (quando aberta).
    pub(crate) fn input_search_row(&mut self, ui: &mut Ui, shown: usize) {
        let Some(query) = self.input_filter.search.as_mut() else {
            return;
        };
        let mut close = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (icon, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            Icon::Search.paint(ui.painter(), icon, color::text_dim());
            let edit = ui.add(
                egui::TextEdit::singleline(query)
                    .hint_text("Buscar entrada pelo nome ou número…")
                    .desired_width(260.0),
            );
            if std::mem::take(&mut self.input_filter.search_focus) {
                edit.request_focus();
            }
            if edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
            ui.label(
                RichText::new(if shown == 1 {
                    "1 entrada".to_owned()
                } else {
                    format!("{shown} entradas")
                })
                .size(12.0)
                .color(color::text_dim()),
            );
            if crate::widgets::icon_button(ui, Icon::Close, "Fechar a busca", None).clicked() {
                close = true;
            }
        });
        ui.add_space(4.0);
        if close {
            self.input_filter.search = None;
        }
    }

    /// Texto quando o filtro não mostra nenhuma entrada.
    pub(crate) fn empty_filter_text(&self) -> String {
        match self.input_filter.category {
            Some(c) => format!(
                "Nenhuma entrada na categoria {}.\nArraste a miniatura de uma entrada até o \
                 botão da cor, ou use o botão direito → Categoria.",
                self.engine.categories().label(usize::from(c))
            ),
            None => "Nenhuma entrada com esse nome.".to_owned(),
        }
    }

    /// Janelinha para dar nome a uma categoria (botão direito na cor).
    fn category_rename_window(&mut self, ctx: &egui::Context) {
        let Some((c, mut text)) = self.input_filter.renaming.take() else {
            return;
        };
        let index = usize::from(c);
        let mut open = true;
        let mut done = false;
        let mut clear = false;
        egui::Window::new(
            RichText::new(format!("Categoria {}", CATEGORY_COLORS[index]))
                .font(crate::theme::titulo(14.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("renomear-categoria"))
        .collapsible(false)
        .resizable(false)
        .fixed_size([260.0, 0.0])
        .default_pos(ctx.pointer_latest_pos().unwrap_or_default() + vec2(16.0, -20.0))
        .open(&mut open)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(3), color::category(index));
                ui.label(RichText::new("Nome").color(color::text_dim()));
            });
            let edit = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(CATEGORY_COLORS[index])
                    .desired_width(f32::INFINITY),
            );
            // Abre já pronto para digitar.
            if ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = true;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Sem nome").clicked() {
                    clear = true;
                }
                if crate::dialogs::primary_button(ui, "OK").clicked() {
                    done = true;
                }
            });
        });
        if clear {
            text.clear();
            done = true;
        }
        if done {
            let name = text.trim().to_owned();
            if let Err(e) = self
                .engine
                .update_settings(|s| s.categories.names[index] = name)
            {
                self.toasts.error(format!("Categoria: {e}"));
            }
        } else if open {
            self.input_filter.renaming = Some((c, text));
        }
    }
}

/// Fundo de um botão da coluna (cor da categoria, ou o botão comum), com
/// contorno quando escolhido.
fn paint_strip_button(
    ui: &Ui,
    rect: Rect,
    resp: &egui::Response,
    fill: Option<egui::Color32>,
    selected: bool,
) {
    let painter = ui.painter();
    let base = fill.unwrap_or_else(color::button);
    let shown = match (fill, resp.hovered(), selected) {
        (Some(c), _, true) => c,
        (Some(c), true, false) => c.gamma_multiply(0.85),
        (Some(c), false, false) => c.gamma_multiply(0.6),
        (None, true, _) => color::button_hover(),
        (None, false, _) => base,
    };
    painter.rect_filled(rect, CornerRadius::same(4), shown);
    if selected {
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(2.0, color::text()),
            StrokeKind::Inside,
        );
    } else if fill.is_none() {
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, color::border()),
            StrokeKind::Inside,
        );
    }
}
