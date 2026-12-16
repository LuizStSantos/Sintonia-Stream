//! Janela "Loudness do Master": medidores e leituras BS.1770.

use egui::{ComboBox, RichText, Sense, Ui, vec2};
use sintonia_engine::core::audio::linear_to_db;
use sintonia_engine::core::loudness::{LoudnessMode, LoudnessStandard, format_db};
use sintonia_engine::core::time::format_hms;

use super::{loudness_color, paint_loudness_bar};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{decimal_br, fixed_text, labeled_button, paint_vertical_meter};

fn reading(ui: &mut Ui, label: &str, value: String, c: egui::Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(color::text_dim()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).monospace().size(13.0).color(c));
        });
    });
    ui.separator();
}

pub(crate) fn show(ctx: &egui::Context, app: &mut SintoniaApp, open: &mut bool) {
    let mixer = app.snapshot.mixer.clone();
    let l = mixer.loudness;
    let config = l.config.unwrap_or_default();
    egui::Window::new(
        RichText::new("Loudness do Master")
            .font(theme::titulo(16.0))
            .color(color::text()),
    )
    .centered(
        ctx,
        egui::Id::unique("janela-loudness"),
        ctx.content_rect().center(),
    )
    .open(open)
    .collapsible(false)
    .resizable(false)
    .fixed_size([400.0, 0.0])
    .show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("MASTER")
                    .font(theme::titulo(15.0))
                    .color(color::accent()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let current = format!(
                    "{} · {} {}",
                    config.standard.label(),
                    format_db(Some(config.target.integrated_lufs)),
                    config.standard.unit()
                );
                let mut chosen = config.standard;
                ComboBox::from_id_salt("loudness_std")
                    .width(210.0)
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for s in LoudnessStandard::ALL {
                            ui.selectable_value(&mut chosen, s, s.label());
                        }
                    });
                if chosen != config.standard
                    && let Err(e) = app
                        .engine
                        .update_settings(|s| s.audio.loudness_standard = chosen)
                {
                    app.toasts.error(format!("Falha ao salvar: {e}"));
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_top(|ui| {
            let h = 230.0;
            // Colunas de largura fixa: os números embaixo das barras mudam o tempo
            // todo (−9.8, −15.3, −∞) e não podem empurrar o resto da janela.
            const COL: f32 = 46.0;
            let small = egui::FontId::proportional(11.0);
            let mono = egui::FontId::monospace(11.0);
            // Pico (dBFS)
            ui.vertical(|ui| {
                ui.set_width(COL);
                fixed_text(
                    ui,
                    vec2(COL, 16.0),
                    "dBFS",
                    small.clone(),
                    color::text_dim(),
                    egui::Align2::CENTER_CENTER,
                );
                ui.horizontal(|ui| {
                    ui.add_space((COL - 26.0) / 2.0);
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, h), Sense::hover());
                    paint_vertical_meter(ui, r, mixer.master_levels);
                });
                let peak = mixer.master_levels[0].max(mixer.master_levels[1]);
                fixed_text(
                    ui,
                    vec2(COL, 16.0),
                    format_db(Some(linear_to_db(peak))),
                    mono.clone(),
                    color::text(),
                    egui::Align2::CENTER_CENTER,
                );
            });
            // Loudness de curto prazo com faixa do alvo
            ui.vertical(|ui| {
                ui.set_width(COL);
                fixed_text(
                    ui,
                    vec2(COL, 16.0),
                    "LUFS",
                    small.clone(),
                    color::text_dim(),
                    egui::Align2::CENTER_CENTER,
                );
                ui.horizontal(|ui| {
                    ui.add_space((COL - 26.0) / 2.0);
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, h), Sense::hover());
                    paint_loudness_bar(
                        ui,
                        r,
                        l.short_term,
                        Some((config.target.integrated_lufs, config.target.tolerance_lu)),
                    );
                });
                fixed_text(
                    ui,
                    vec2(COL, 16.0),
                    format_db(l.short_term),
                    mono,
                    color::info(),
                    egui::Align2::CENTER_CENTER,
                );
            });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                super::status_frame(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Integrado (I)").color(color::text_dim()));
                    let c = loudness_color(l.in_target());
                    ui.horizontal(|ui| {
                        // Largura fixa para "−15.4", "−9.8" ou "—": a unidade não dança.
                        fixed_text(
                            ui,
                            vec2(118.0, 40.0),
                            format_db(l.integrated),
                            egui::FontId::monospace(32.0),
                            c,
                            egui::Align2::LEFT_CENTER,
                        );
                        ui.label(RichText::new(config.standard.unit()).color(color::text_dim()));
                    });
                    let status = match l.in_target() {
                        Some(true) => format!(
                            "Dentro do alvo ({} ±{} LU)",
                            format_db(Some(config.target.integrated_lufs)),
                            decimal_br(format!("{:.1}", config.target.tolerance_lu))
                        ),
                        Some(false) => "Fora do alvo".to_owned(),
                        None => "Medindo… (alguns segundos de áudio)".to_owned(),
                    };
                    // Uma linha só, sempre da mesma altura (quebrar mudava a altura da janela).
                    let w = ui.available_width();
                    fixed_text(
                        ui,
                        vec2(w, 16.0),
                        status,
                        egui::FontId::proportional(11.0),
                        c,
                        egui::Align2::LEFT_CENTER,
                    );
                });
                ui.add_space(4.0);
                reading(
                    ui,
                    "Momentâneo (M)",
                    format!("{} LUFS", format_db(l.momentary)),
                    color::text(),
                );
                reading(
                    ui,
                    "Curto prazo (S)",
                    format!("{} LUFS", format_db(l.short_term)),
                    color::text(),
                );
                reading(
                    ui,
                    "Faixa (LRA)",
                    l.range_lu
                        .map_or("—".to_owned(), |r| decimal_br(format!("{r:.1} LU"))),
                    color::text(),
                );
                let tp_color = if l.true_peak_over() {
                    color::program()
                } else {
                    color::preview()
                };
                reading(
                    ui,
                    "Pico real (TP)",
                    format!("{} dBTP", format_db(l.true_peak_dbtp)),
                    tp_color,
                );
                let gain = if config.mode.normalizes() {
                    decimal_br(format!("{:+.1} dB", l.gain_db))
                } else {
                    "desligado".to_owned()
                };
                reading(ui, "Ganho automático", gain, color::accent());
                reading(ui, "Medindo há", format_hms(l.measuring_for), color::text());
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Volume").color(color::text_dim()));
            let mut v = mixer.master_volume;
            ui.spacing_mut().slider_width = 250.0;
            if ui
                .add(egui::Slider::new(&mut v, 0.0..=2.0).show_value(false))
                .changed()
            {
                app.engine.set_master_volume(v);
            }
            fixed_text(
                ui,
                vec2(52.0, 20.0),
                format_db(Some(linear_to_db(v))),
                egui::FontId::monospace(12.5),
                color::text(),
                egui::Align2::RIGHT_CENTER,
            );
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            // Tamanho fixo e texto curto: o estado vai na cor (um texto mais longo,
            // como "Normalizar: desligado", alargava a janela além da barra de título).
            let w = (ui.available_width() - 12.0) / 3.0;
            let muted = mixer.master_muted;
            if labeled_button(
                ui,
                Some(if muted {
                    Icon::SpeakerMute
                } else {
                    Icon::Speaker
                }),
                "Mudo",
                vec2(w, 30.0),
                muted.then(color::program),
                true,
            )
            .on_hover_text(if muted {
                "Master silenciado — clique para ligar"
            } else {
                "Silenciar o master"
            })
            .clicked()
            {
                app.engine.set_master_muted(!muted);
            }
            if labeled_button(
                ui,
                Some(Icon::Refresh),
                "Zerar medição",
                vec2(w, 30.0),
                None,
                true,
            )
            .on_hover_text("Recomeça a medição integrada (I), LRA e pico")
            .clicked()
            {
                app.engine.reset_loudness();
            }
            let on = config.mode.normalizes();
            if labeled_button(
                ui,
                None,
                "Normalizar",
                vec2(w, 30.0),
                on.then(color::preview),
                true,
            )
            .on_hover_text(if on {
                "Normalização automática ligada (com limitador de pico) — clique para só medir"
            } else {
                "Normalização automática desligada (só mede) — clique para ligar"
            })
            .clicked()
            {
                let mode = if on {
                    LoudnessMode::Measure
                } else {
                    LoudnessMode::NormalizeAndLimit
                };
                if let Err(e) = app.engine.update_settings(|s| s.audio.loudness_mode = mode) {
                    app.toasts.error(format!("Falha ao salvar: {e}"));
                }
            }
        });
    });
}
