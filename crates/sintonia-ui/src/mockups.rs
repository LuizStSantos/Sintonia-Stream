//! Modelos visuais para o operador aprovar antes de virar interface de
//! verdade. Só aparecem com `SINTONIA_MODELOS=transmitir`.

use egui::{Color32, FontId, RichText, Ui, pos2, vec2};

use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{labeled_button, paint_icon_text, split_button};

#[derive(Clone, Copy)]
enum State {
    Parado,
    NoAr,
    Reconectando,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Parado => "Parado",
            Self::NoAr => "No ar (2 de 5 destinos)",
            Self::Reconectando => "Reconectando (1 de 5)",
        }
    }
    fn fill(self) -> Option<Color32> {
        match self {
            Self::Parado => None,
            Self::NoAr => Some(color::program()),
            Self::Reconectando => Some(color::warning().gamma_multiply(0.85)),
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::Parado => "Transmitir",
            Self::NoAr => "AO VIVO 00:12:34",
            Self::Reconectando => "Reconectando…",
        }
    }
    fn count(self) -> &'static str {
        match self {
            Self::Parado => "0/5",
            Self::NoAr => "2/5",
            Self::Reconectando => "1/5",
        }
    }
    fn dots(self) -> [Option<Color32>; 5] {
        match self {
            Self::Parado => [None; 5],
            Self::NoAr => [
                Some(color::on_color()),
                Some(color::on_color()),
                None,
                None,
                None,
            ],
            Self::Reconectando => [Some(color::on_color()), None, None, None, None],
        }
    }
}

const H: f32 = 32.0;

/// Nome, descrição e desenho de um modelo.
type Model = (&'static str, &'static str, fn(&mut Ui, State));

fn fg(state: State) -> Color32 {
    if state.fill().is_some() {
        color::on_color()
    } else {
        color::text()
    }
}

/// Modelo A: [ ((•)) Transmitir | ⌃ 0/5 ]
fn model_a(ui: &mut Ui, state: State) {
    let (_, _, l, r) = split_button(ui, vec2(214.0, H), 152.0, state.fill());
    paint_icon_text(
        ui,
        l,
        Some(Icon::Broadcast),
        state.text(),
        theme::forte(13.0),
        fg(state),
    );
    paint_icon_text(
        ui,
        r,
        Some(Icon::ChevronUp),
        state.count(),
        theme::forte(13.0),
        fg(state),
    );
}

/// Modelo B: [ ((•)) Transmitir | ● ● ○ ○ ○ ]
fn model_b(ui: &mut Ui, state: State) {
    let (_, _, l, r) = split_button(ui, vec2(222.0, H), 152.0, state.fill());
    paint_icon_text(
        ui,
        l,
        Some(Icon::Broadcast),
        state.text(),
        theme::forte(13.0),
        fg(state),
    );
    let painter = ui.painter_at(r);
    let step = 11.0;
    let x0 = r.center().x - step * 2.0;
    for (i, dot) in state.dots().iter().enumerate() {
        let c = pos2(x0 + step * i as f32, r.center().y);
        match dot {
            Some(col) => {
                painter.circle_filled(c, 3.5, *col);
            }
            None => {
                painter.circle_stroke(
                    c,
                    3.0,
                    egui::Stroke::new(
                        1.2,
                        if state.fill().is_some() {
                            color::on_color().gamma_multiply(0.5)
                        } else {
                            color::text_faint()
                        },
                    ),
                );
            }
        }
    }
}

/// Modelo C: [ ● Transmitir  0/5 | ⌃ ]
fn model_c(ui: &mut Ui, state: State) {
    let (_, _, l, r) = split_button(ui, vec2(232.0, H), 198.0, state.fill());
    let painter = ui.painter_at(l);
    let c = fg(state);
    let dot = match state {
        State::Parado => color::text_faint(),
        _ => color::on_color(),
    };
    painter.circle_filled(pos2(l.min.x + 16.0, l.center().y), 4.5, dot);
    let text = painter.layout_no_wrap(state.text().to_owned(), theme::forte(13.0), c);
    painter.galley(
        pos2(l.min.x + 28.0, l.center().y - text.size().y / 2.0),
        text,
        c,
    );
    let count = painter.layout_no_wrap(state.count().to_owned(), FontId::monospace(11.5), c);
    let chip = egui::Rect::from_min_size(
        pos2(l.max.x - count.size().x - 18.0, l.center().y - 9.0),
        vec2(count.size().x + 10.0, 18.0),
    );
    painter.rect_filled(
        chip,
        egui::CornerRadius::same(9),
        if state.fill().is_some() {
            Color32::from_black_alpha(60)
        } else {
            color::well()
        },
    );
    painter.galley(
        pos2(chip.min.x + 5.0, chip.center().y - count.size().y / 2.0),
        count,
        c,
    );
    paint_icon_text(ui, r, Some(Icon::ChevronUp), "", theme::forte(13.0), c);
}

pub(crate) fn mockup_window(ctx: &egui::Context) {
    if std::env::var("SINTONIA_MODELOS").ok().as_deref() != Some("transmitir") {
        return;
    }
    egui::Window::new(
        RichText::new("Modelos do botão Transmitir")
            .font(theme::titulo(16.0))
            .color(color::text()),
    )
    .id(egui::Id::unique("modelos-transmitir"))
    .fixed_pos(pos2(40.0, 70.0))
    .resizable(false)
    .collapsible(false)
    .show(ctx, |ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        let models: [Model; 3] = [
            (
                "Modelo A",
                "Um botão só: Transmitir | contador com a seta do menu de destinos",
                model_a,
            ),
            (
                "Modelo B",
                "Um botão só: Transmitir | uma bolinha por destino (acesa = no ar)",
                model_b,
            ),
            (
                "Modelo C",
                "Luz de estado + texto + contador em etiqueta | seta do menu",
                model_c,
            ),
        ];
        egui::Grid::new("modelos-grade")
            .spacing([28.0, 18.0])
            .show(ui, |ui| {
                ui.label("");
                for st in [State::Parado, State::NoAr, State::Reconectando] {
                    ui.label(RichText::new(st.label()).color(color::text_dim()));
                }
                ui.end_row();
                for (name, desc, draw) in models {
                    ui.vertical(|ui| {
                        ui.set_width(230.0);
                        ui.label(RichText::new(name).font(theme::forte(15.0)));
                        ui.add(
                            egui::Label::new(
                                RichText::new(desc).size(11.5).color(color::text_dim()),
                            )
                            .wrap(),
                        );
                    });
                    for st in [State::Parado, State::NoAr, State::Reconectando] {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            // Como fica na barra: engrenagem ao lado.
                            labeled_button(ui, Some(Icon::Gear), "", vec2(32.0, H), None, true);
                            draw(ui, st);
                        });
                    }
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Em todos: clicar em \"Transmitir\" liga/desliga os destinos habilitados; \
                 clicar à direita da linha abre a lista de destinos.",
            )
            .size(12.0)
            .color(color::text_dim()),
        );
    });
}
