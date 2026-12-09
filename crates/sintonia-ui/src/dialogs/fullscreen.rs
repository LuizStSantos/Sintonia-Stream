//! Configurações → Tela cheia: em qual monitor a Tela cheia de retorno (o
//! Output num monitor, projetor ou TV) abre — como no Sintonia Teleprompter,
//! pelo nome do aparelho e pela posição na mesa, não pela numeração do
//! sistema —, se abre sozinha ao iniciar o programa e o que mostra.

use egui::{
    Align, Align2, ComboBox, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use sintonia_engine::core::automation::TelaCheiaMostra;
use sintonia_engine::core::settings::FullscreenSettings;

use super::section;
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::screens::{MonitorChoice, Place, place_from};
use crate::theme::{self, color};

/// Largura dos cartões de monitor.
const CARD_WIDTH: f32 = 520.0;

pub(super) fn page(ui: &mut Ui, draft: &mut FullscreenSettings, app: &SintoniaApp) {
    let monitors = &app.screens.monitors;
    section(ui, "ONDE ABRE");
    hint(
        ui,
        "Os monitores aparecem com o nome do aparelho e na ordem em que estão na \
         mesa (o 1 é o da esquerda) — não na numeração do Windows. Clique para escolher.",
    );
    ui.add_space(6.0);
    let place = place_from(draft);
    let chosen = app.screens.resolve(&place).map(|m| m.system_index);
    let mut pick: Option<Place> = None;
    if monitors.len() > 1
        && let Some(i) = monitor_map(ui, monitors, chosen)
    {
        pick = Some(Place::Monitor(monitors[i].key.clone()));
    }
    ui.allocate_ui(vec2(CARD_WIDTH, 0.0), |ui| {
        // Sem escolha e sem outro monitor além deste: abre numa janela.
        let in_window = place == Place::Window || chosen.is_none();
        if card(
            ui,
            Icon::Window,
            "Numa janela",
            "Uma janela comum, que você arrasta e redimensiona",
            in_window,
        ) {
            pick = Some(Place::Window);
        }
        for (n, m) in monitors.iter().enumerate() {
            if card(
                ui,
                Icon::Monitor,
                &format!("Monitor {} · {}", n + 1, m.label()),
                &details(m, monitors),
                !in_window && chosen == Some(m.system_index),
            ) {
                pick = Some(Place::Monitor(m.key.clone()));
            }
        }
    });
    if monitors.is_empty() {
        hint(ui, "Não foi possível listar os monitores.");
    }
    match &place {
        Place::Monitor(key) if chosen.is_none() && !monitors.is_empty() => {
            let name = if key.name.is_empty() {
                key.system.trim_start_matches(['\\', '.'])
            } else {
                key.name.as_str()
            };
            warn(
                ui,
                &format!(
                    "O monitor escolhido ({name}) não está ligado agora: a Tela cheia abre \
                     numa janela até ele voltar."
                ),
            );
        }
        Place::Monitor(_)
            if monitors.len() > 1
                && monitors
                    .iter()
                    .any(|m| m.operator && chosen == Some(m.system_index)) =>
        {
            warn(
                ui,
                "Este é o monitor desta janela: a Tela cheia cobre o controle e não abre \
                 sozinha ao iniciar.",
            );
        }
        Place::Auto if chosen.is_some() => hint(
            ui,
            "Nada escolhido ainda: vai no primeiro monitor que não é o desta janela.",
        ),
        _ => {}
    }
    if monitors.len() == 1 {
        warn(
            ui,
            "Só um monitor ligado: em tela cheia, a Tela cheia cobre esta janela (Esc sai).",
        );
    }
    if let Some(place) = pick {
        match place {
            Place::Window => draft.in_window = true,
            Place::Monitor(key) => {
                draft.in_window = false;
                draft.monitor_system = key.system;
                draft.monitor_name = key.name;
            }
            Place::Auto => {}
        }
    }

    ui.add_space(14.0);
    section(ui, "AO INICIAR O PROGRAMA");
    crate::widgets::checkbox(
        ui,
        &mut draft.open_on_start,
        "Abrir a Tela cheia sozinha, já no lugar escolhido acima",
    );
    hint(
        ui,
        "Não abre se o monitor escolhido não estiver ligado ou se for o desta janela \
         (cobriria o controle) — aparece um aviso.",
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        super::field_label(ui, "Mostrar ao abrir");
        show_picker(ui, draft, app);
    });

    ui.add_space(14.0);
    section(ui, "ATALHO");
    hint(
        ui,
        "F11 põe esta janela (a de controle) em tela cheia; não é a Tela cheia de retorno. \
         Na Tela cheia: duplo clique entra e sai da tela cheia, Esc sai.",
    );
}

/// O que a Tela cheia mostra quando abre sozinha.
fn show_picker(ui: &mut Ui, draft: &mut FullscreenSettings, app: &SintoniaApp) {
    let inputs: Vec<String> = app
        .snapshot
        .inputs
        .iter()
        .filter(|i| i.has_video || i.kind == sintonia_engine::core::state::InputKind::Title)
        .map(|i| i.title.clone())
        .collect();
    let current = match draft.show {
        TelaCheiaMostra::Entrada => format!("Entrada · {}", draft.input),
        TelaCheiaMostra::Fechar => TelaCheiaMostra::Output.label().to_owned(),
        other => other.label().to_owned(),
    };
    ComboBox::from_id_salt("tela-cheia-mostrar")
        .width(260.0)
        .truncate()
        .selected_text(current)
        .show_ui(ui, |ui| {
            for show in [
                TelaCheiaMostra::Output,
                TelaCheiaMostra::Preview,
                TelaCheiaMostra::MultiView,
                TelaCheiaMostra::Vertical,
            ] {
                if ui
                    .selectable_label(draft.show == show, show.label())
                    .clicked()
                {
                    draft.show = show;
                    draft.input.clear();
                }
            }
            for title in inputs {
                let on = draft.show == TelaCheiaMostra::Entrada && draft.input == title;
                if ui
                    .selectable_label(on, format!("Entrada · {title}"))
                    .clicked()
                {
                    draft.show = TelaCheiaMostra::Entrada;
                    draft.input = title;
                }
            }
        });
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(color::text_dim()));
}

fn warn(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(color::warning()));
}

/// Tamanho e onde o monitor fica.
fn details(m: &MonitorChoice, all: &[MonitorChoice]) -> String {
    let mut details = vec![format!("{} × {}", m.width, m.height)];
    if m.operator {
        details.push("onde está esta janela".into());
    } else if let Some(side) = side_of(m, all) {
        details.push(side.into());
    }
    if m.primary && !m.operator {
        details.push("principal".into());
    }
    details.join(" · ")
}

/// Cartão de escolha (como no Sintonia Teleprompter): ícone, nome e detalhes.
/// Devolve se foi clicado.
fn card(ui: &mut Ui, icon: Icon, title: &str, details: &str, selected: bool) -> bool {
    let tint = if selected {
        color::info()
    } else {
        color::text_dim()
    };
    let resp = egui::Frame::new()
        .fill(if selected {
            color::info().gamma_multiply(0.15)
        } else {
            color::panel_2()
        })
        .stroke(Stroke::new(
            1.0,
            if selected {
                color::info()
            } else {
                color::border()
            },
        ))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                crate::widgets::icon_label(ui, icon, 22.0, tint);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if selected {
                        crate::widgets::icon_label(ui, Icon::Check, 16.0, color::info());
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(title)
                                        .font(theme::forte(13.0))
                                        .color(color::text()),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(details).size(11.0).color(color::text_faint()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        })
        .response
        .interact(Sense::click());
    ui.add_space(4.0);
    resp.clicked()
}

/// Onde o monitor fica em relação ao da janela principal.
fn side_of(m: &MonitorChoice, all: &[MonitorChoice]) -> Option<&'static str> {
    let op = all.iter().find(|o| o.operator)?;
    let center = |c: &MonitorChoice| {
        (
            c.x as f32 + c.width as f32 / 2.0,
            c.y as f32 + c.height as f32 / 2.0,
        )
    };
    let ((mx, my), (ox, oy)) = (center(m), center(op));
    let (dx, dy) = (mx - ox, my - oy);
    Some(if dx.abs() >= dy.abs() {
        if dx > 0.0 {
            "à direita desta tela"
        } else {
            "à esquerda desta tela"
        }
    } else if dy > 0.0 {
        "abaixo desta tela"
    } else {
        "acima desta tela"
    })
}

/// Os monitores desenhados na posição em que estão na mesa, com o número de
/// cada um; clicar num deles o escolhe. Devolve o clicado.
fn monitor_map(ui: &mut Ui, monitors: &[MonitorChoice], chosen: Option<usize>) -> Option<usize> {
    let left = monitors.iter().map(|m| m.x).min()?;
    let top = monitors.iter().map(|m| m.y).min()?;
    let right = monitors.iter().map(|m| m.x + m.width as i32).max()?;
    let bottom = monitors.iter().map(|m| m.y + m.height as i32).max()?;
    let (w, h) = ((right - left).max(1) as f32, (bottom - top).max(1) as f32);
    let (rect, _) = ui.allocate_exact_size(vec2(CARD_WIDTH, 110.0), Sense::hover());
    let scale = ((rect.width() - 8.0) / w).min((rect.height() - 8.0) / h);
    let origin = rect.center() - vec2(w * scale / 2.0, h * scale / 2.0);
    let mut clicked = None;
    for (i, m) in monitors.iter().enumerate() {
        let r = Rect::from_min_size(
            origin + vec2((m.x - left) as f32 * scale, (m.y - top) as f32 * scale),
            vec2(m.width as f32 * scale, m.height as f32 * scale),
        )
        .shrink(2.0);
        let resp = ui.interact(r, ui.scope_id().with(("mapa-monitor", i)), Sense::click());
        let on = chosen == Some(m.system_index);
        let fill = if on {
            color::info().gamma_multiply(0.35)
        } else if resp.hovered() {
            color::button_hover()
        } else {
            color::panel_2()
        };
        let painter = ui.painter();
        painter.rect(
            r,
            3.0,
            fill,
            Stroke::new(1.0, if on { color::info() } else { color::border() }),
            StrokeKind::Inside,
        );
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            (i + 1).to_string(),
            FontId::proportional((r.height() * 0.4).clamp(10.0, 26.0)),
            color::text(),
        );
        if m.operator && r.height() > 40.0 {
            painter.text(
                pos2(r.center().x, r.bottom() - 4.0),
                Align2::CENTER_BOTTOM,
                "esta janela",
                FontId::proportional(10.0),
                color::text_faint(),
            );
        }
        let tip = format!("Monitor {} · {}", i + 1, m.label());
        if resp.on_hover_text(tip).clicked() {
            clicked = Some(i);
        }
    }
    ui.add_space(8.0);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::MonitorKey;

    fn monitor(x: i32, operator: bool) -> MonitorChoice {
        MonitorChoice {
            system_index: 0,
            key: MonitorKey::default(),
            primary: operator,
            operator,
            x,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.0,
        }
    }

    #[test]
    fn side_is_relative_to_this_window() {
        let all = [
            monitor(-1920, false),
            monitor(0, true),
            monitor(1920, false),
        ];
        assert_eq!(side_of(&all[0], &all), Some("à esquerda desta tela"));
        assert_eq!(side_of(&all[2], &all), Some("à direita desta tela"));
        let mut above = monitor(0, false);
        above.y = -1080;
        assert_eq!(side_of(&above, &all), Some("acima desta tela"));
    }
}
