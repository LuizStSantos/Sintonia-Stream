//! Janela "Camadas de overlay" (a Overlay Settings do vMix): um cartão por
//! camada com o que está nela agora (miniatura e estado), o efeito, a duração do
//! efeito e o tempo no ar.

use egui::{Align, Align2, ComboBox, DragValue, Layout, Rect, RichText, Sense, Ui, vec2};
use sintonia_engine::core::TransitionKind;
use sintonia_engine::core::overlay::{OVERLAY_CHANNELS, OverlayChannelConfig};
use sintonia_engine::core::state::InputKind;
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::dialogs::field_label;
use crate::icons::{Icon, kind_icon};
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::labeled_button;

/// Opções de tempo no ar (s; 0 = até tirar).
const DURATIONS: [u32; 7] = [0, 5, 8, 10, 15, 30, 60];
const WIN_W: f32 = 820.0;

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
        .fixed_size([WIN_W, 0.0])
        .open(&mut open)
        .show(ctx, |ui| {
            if self.locked {
                ui.disable();
            }
            let gap = 12.0;
            let w = (ui.available_width() - gap) / 2.0;
            for pair in (0..OVERLAY_CHANNELS).collect::<Vec<_>>().chunks(2) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for &ch in pair {
                        ui.allocate_ui_with_layout(
                            vec2(w, 150.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                self.channel_card(ui, ch, &mut configs[ch]);
                            },
                        );
                    }
                });
                ui.add_space(gap);
            }
            ui.horizontal(|ui| {
                Icon::Info.paint(
                    ui.painter(),
                    Rect::from_min_size(ui.cursor().min + vec2(0.0, 2.0), vec2(14.0, 14.0)),
                    color::text_dim(),
                );
                ui.add_space(20.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Botões 1–4 de cada entrada: clique entra/sai do Output com o efeito \
                             da camada; botão direito mostra só no Preview (vai ao Output na \
                             próxima transição). A camada 1 fica embaixo e a 4 por cima.",
                        )
                        .size(12.0)
                        .color(color::text_dim()),
                    )
                    .wrap(),
                );
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let busy = self
                    .snapshot
                    .mixer
                    .overlays
                    .iter()
                    .any(|o| o.is_busy() && !o.locked);
                if labeled_button(
                    ui,
                    Some(Icon::TextT),
                    "Composer…",
                    vec2(130.0, 32.0),
                    None,
                    true,
                )
                .clicked()
                {
                    self.open_composer(None);
                }
                if labeled_button(
                    ui,
                    Some(Icon::Database),
                    "Fontes de dados…",
                    vec2(160.0, 32.0),
                    None,
                    true,
                )
                .clicked()
                {
                    self.open_sources();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if labeled_button(
                        ui,
                        Some(Icon::Close),
                        "Tirar todas do ar",
                        vec2(170.0, 32.0),
                        busy.then(color::program),
                        busy,
                    )
                    .clicked()
                    {
                        self.engine.overlay_out_all();
                    }
                });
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

    /// Cartão de uma camada: número, estado, miniatura e ajustes do efeito.
    fn channel_card(&mut self, ui: &mut Ui, ch: usize, cfg: &mut OverlayChannelConfig) {
        let state = self.snapshot.mixer.overlays[ch];
        let shown = state.input.or(state.preview);
        let info = shown
            .and_then(|id| self.snapshot.inputs.iter().find(|i| i.id == id))
            .cloned();
        let (tone, label) = match (state.input, state.preview) {
            (Some(_), _) if state.leaving => (color::warning(), "SAINDO".to_owned()),
            (Some(_), _) => (
                color::program(),
                format!(
                    "NO AR {}",
                    format_hms(std::time::Duration::from_secs(state.on_air_secs))
                ),
            ),
            (None, Some(_)) => (color::preview(), "SÓ NO PREVIEW".to_owned()),
            (None, None) => (color::text_dim(), "VAZIA".to_owned()),
        };
        kit::card(state.is_busy()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (badge, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                let busy = state.is_busy();
                ui.painter().rect_filled(
                    badge,
                    8,
                    if busy {
                        color::program()
                    } else {
                        color::panel_2()
                    },
                );
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    (ch + 1).to_string(),
                    theme::titulo(16.0),
                    if busy {
                        color::on_color()
                    } else {
                        color::text_dim()
                    },
                );
                ui.label(RichText::new(format!("Camada {}", ch + 1)).font(theme::forte(13.5)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.locked {
                        // Travada: só a automação põe ou tira; a PlayList também tira.
                        ui.label(RichText::new("Travada").color(color::text_dim()))
                            .on_hover_text(
                                "Só a automação põe ou tira nesta camada (a PlayList também \
                                 tira); a tela, a API e \"Tirar todas do ar\" não mexem. \
                                 Destrave em Configurações → Camadas de overlay.",
                            );
                    } else if state.is_busy()
                        && ui
                            .add(egui::Button::new("Tirar").min_size(vec2(56.0, 26.0)))
                            .on_hover_text("Tira esta camada do Output (com o efeito)")
                            .clicked()
                        && let Err(e) = self.engine.overlay_out(ch)
                    {
                        self.toasts.error(format!("Overlay: {e}"));
                    }
                    kit::status_pill(ui, &label, tone, state.is_busy() && !state.leaving);
                });
            });
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                let (thumb, _) = ui.allocate_exact_size(vec2(128.0, 72.0), Sense::hover());
                let tex = info.as_ref().and_then(|i| {
                    (i.has_video || i.kind == InputKind::Title)
                        .then(|| self.textures.thumb(i.id))
                        .flatten()
                });
                let icon = info.as_ref().map_or(Icon::Layers, |i| kind_icon(i.kind));
                let tally = match (state.input, state.preview) {
                    (Some(_), _) => Some(color::program()),
                    (None, Some(_)) => Some(color::preview()),
                    _ => None,
                };
                kit::video_thumb(ui, thumb, tex, tally, icon);
                ui.vertical(|ui| {
                    let title = info.as_ref().map_or_else(
                        || "Nada nesta camada".to_owned(),
                        |i| format!("{} · {}", i.number, i.title),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(title).font(theme::forte(13.0)).color(
                            if info.is_some() {
                                color::text()
                            } else {
                                color::text_faint()
                            },
                        ))
                        .truncate(),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        field_label(ui, "Efeito");
                        ComboBox::from_id_salt(("efeito-camada", ch))
                            .width(84.0)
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
                    });
                    ui.horizontal(|ui| {
                        field_label(ui, "Tempo no ar");
                        ComboBox::from_id_salt(("tempo-camada", ch))
                            .width(100.0)
                            .selected_text(duration_label(cfg.duration_secs))
                            .show_ui(ui, |ui| {
                                for d in DURATIONS {
                                    ui.selectable_value(
                                        &mut cfg.duration_secs,
                                        d,
                                        duration_label(d),
                                    );
                                }
                            });
                    });
                });
            });
        });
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
