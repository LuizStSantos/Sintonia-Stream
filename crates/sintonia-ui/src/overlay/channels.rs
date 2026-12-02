//! Janela "Camadas de overlay" (a Overlay Settings do vMix): efeito, duração do
//! efeito e tempo no ar de cada camada, e o que está nela agora.

use egui::{Align, Align2, ComboBox, CornerRadius, DragValue, Layout, RichText, Sense, vec2};
use sintonia_engine::core::TransitionKind;
use sintonia_engine::core::overlay::OverlayChannelConfig;
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::dialogs::{field_label, secondary_button};
use crate::theme::{self, color};

/// Opções de tempo no ar (s; 0 = até tirar).
const DURATIONS: [u32; 7] = [0, 5, 8, 10, 15, 30, 60];

fn duration_label(secs: u32) -> String {
    if secs == 0 {
        "Até tirar".into()
    } else {
        format!("{secs} s")
    }
}

impl SintoniaApp {
    pub(crate) fn channels_window(&mut self, ctx: &egui::Context) {
        let mut configs = self.engine.settings().overlays.channels;
        let before = configs;
        let mut open = true;
        egui::Window::new(
            RichText::new("Camadas de overlay")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-camadas-overlay"))
        .pivot(Align2::RIGHT_BOTTOM)
        .default_pos(ctx.content_rect().right_bottom() - vec2(20.0, 90.0))
        .collapsible(false)
        .resizable(false)
        .fixed_size([760.0, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            egui::Grid::new("grade-camadas")
                .num_columns(6)
                .spacing([14.0, 10.0])
                .show(ui, |ui| {
                    for h in [
                        "Camada",
                        "Efeito",
                        "Duração do efeito",
                        "Tempo no ar",
                        "Agora",
                        "",
                    ] {
                        field_label(ui, h);
                    }
                    ui.end_row();
                    for (ch, cfg) in configs.iter_mut().enumerate() {
                        self.channel_row(ui, ch, cfg);
                        ui.end_row();
                    }
                });
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Botões 1–4 de cada entrada — clique: entra/sai do Output com o efeito \
                             da camada · botão direito: só no Preview (vai ao Output na próxima \
                             transição). A camada 1 fica embaixo e a 4 por cima.",
                        )
                        .size(12.0)
                        .color(color::text_dim()),
                    )
                    .wrap(),
                );
            });
            ui.add_space(6.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = self.snapshot.mixer.overlays.iter().any(|o| o.is_busy());
                if ui
                    .add_enabled(
                        busy,
                        egui::Button::new("Tirar todas do ar").min_size(vec2(140.0, 30.0)),
                    )
                    .clicked()
                {
                    self.engine.overlay_out_all();
                }
                if secondary_button(ui, "Composer…").clicked() {
                    self.open_composer(None);
                }
                if secondary_button(ui, "Fontes de dados…").clicked() {
                    self.open_sources();
                }
            });
        });
        if configs != before
            && let Err(e) = self
                .engine
                .update_settings(|s| s.overlays.channels = configs)
        {
            self.toasts
                .error(format!("Falha ao salvar as camadas: {e}"));
        }
        self.overlay.channels_open = open;
    }

    fn channel_row(&mut self, ui: &mut egui::Ui, ch: usize, cfg: &mut OverlayChannelConfig) {
        let state = self.snapshot.mixer.overlays[ch];
        let (badge, _) = ui.allocate_exact_size(vec2(28.0, 26.0), Sense::hover());
        let busy = state.is_busy();
        ui.painter().rect_filled(
            badge,
            CornerRadius::same(6),
            if busy {
                color::program()
            } else {
                color::button()
            },
        );
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            (ch + 1).to_string(),
            theme::forte(13.0),
            if busy {
                color::on_color()
            } else {
                color::text_dim()
            },
        );
        ComboBox::from_id_salt(("efeito-camada", ch))
            .width(110.0)
            .selected_text(cfg.effect.label())
            .show_ui(ui, |ui| {
                for k in TransitionKind::ALL {
                    ui.selectable_value(&mut cfg.effect, k, k.label());
                }
            });
        ui.add_enabled(
            cfg.effect != TransitionKind::Cut,
            DragValue::new(&mut cfg.effect_ms)
                .range(0..=5000)
                .speed(10)
                .suffix(" ms"),
        );
        ComboBox::from_id_salt(("tempo-camada", ch))
            .width(100.0)
            .selected_text(duration_label(cfg.duration_secs))
            .show_ui(ui, |ui| {
                for d in DURATIONS {
                    ui.selectable_value(&mut cfg.duration_secs, d, duration_label(d));
                }
            });
        let now = match (state.input, state.preview) {
            (Some(id), _) => {
                let what = if state.leaving {
                    "saindo".to_owned()
                } else {
                    format!(
                        "no ar · {}",
                        format_hms(std::time::Duration::from_secs(state.on_air_secs))
                    )
                };
                RichText::new(format!(
                    "{} — {what}",
                    self.input_title(id).unwrap_or_default()
                ))
                .color(color::program())
            }
            (None, Some(id)) => RichText::new(format!(
                "{} — só no Preview",
                self.input_title(id).unwrap_or_default()
            ))
            .color(color::preview()),
            (None, None) => RichText::new("vazia").color(color::text_faint()),
        };
        ui.allocate_ui(vec2(250.0, 26.0), |ui| {
            ui.add(egui::Label::new(now.size(12.5)).truncate());
        });
        if ui
            .add_enabled(busy, egui::Button::new("Tirar").min_size(vec2(64.0, 26.0)))
            .clicked()
        {
            self.engine.overlay_out(ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_labels() {
        assert_eq!(duration_label(0), "Até tirar");
        assert_eq!(duration_label(8), "8 s");
        assert_eq!(DURATIONS.len(), 7);
    }
}
