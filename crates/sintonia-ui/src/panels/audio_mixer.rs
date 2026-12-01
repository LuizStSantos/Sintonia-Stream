//! Mixer de áudio: canal Master + um canal por entrada com áudio.

use egui::{RichText, ScrollArea, Sense, Ui, vec2};
use sintonia_engine::core::audio::linear_to_db;

use crate::app::SintoniaApp;
use crate::theme::color;
use crate::widgets::paint_vertical_meter;

const STRIP_W: f32 = 60.0;

struct StripActions {
    volume: Option<f32>,
    toggle_mute: bool,
    toggle_follow: bool,
}

fn db_text(volume: f32) -> String {
    if volume <= 0.0001 {
        "-∞".to_owned()
    } else {
        format!("{:+.1}", linear_to_db(volume))
    }
}

fn strip(
    ui: &mut Ui,
    title: &str,
    levels: [f32; 2],
    volume: f32,
    muted: Option<bool>,
    follow: Option<bool>,
    highlight: Option<egui::Color32>,
) -> StripActions {
    let mut actions = StripActions {
        volume: None,
        toggle_mute: false,
        toggle_follow: false,
    };
    ui.vertical(|ui| {
        ui.set_width(STRIP_W);
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut title_text = RichText::new(title).small().strong();
        if let Some(c) = highlight {
            title_text = title_text.color(c);
        }
        ui.add(egui::Label::new(title_text).truncate());
        let fader_h = (ui.available_height() - 64.0).clamp(50.0, 260.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let (meter, _) = ui.allocate_exact_size(vec2(16.0, fader_h), Sense::hover());
            paint_vertical_meter(ui, meter, levels);
            let mut v = volume;
            ui.spacing_mut().slider_width = fader_h;
            let r = ui.add(
                egui::Slider::new(&mut v, 0.0..=2.0)
                    .vertical()
                    .show_value(false),
            );
            if r.changed() {
                actions.volume = Some(v);
            }
            r.on_hover_text("Volume (duplo clique no valor para 0 dB)");
        });
        ui.label(RichText::new(db_text(volume)).monospace().size(10.5));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if let Some(m) = muted {
                let mut b =
                    egui::Button::new(RichText::new("M").size(11.0)).min_size(vec2(26.0, 18.0));
                if m {
                    b = b.fill(color::program());
                }
                if ui.add(b).on_hover_text("Silenciar").clicked() {
                    actions.toggle_mute = true;
                }
            }
            if let Some(f) = follow {
                let mut b =
                    egui::Button::new(RichText::new("A").size(11.0)).min_size(vec2(26.0, 18.0));
                if f {
                    b = b.fill(color::preview().gamma_multiply(0.8));
                }
                if ui
                    .add(b)
                    .on_hover_text("Áudio automático: só toca quando a entrada está no Output")
                    .clicked()
                {
                    actions.toggle_follow = true;
                }
            }
        });
    });
    actions
}

impl SintoniaApp {
    pub(crate) fn audio_mixer(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("MIXER DE ÁUDIO")
                .small()
                .color(color::text_dim()),
        );
        ui.separator();
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let mixer = self.snapshot.mixer.clone();
                    let master = strip(
                        ui,
                        "MASTER",
                        mixer.master_levels,
                        mixer.master_volume,
                        None,
                        None,
                        Some(color::accent()),
                    );
                    if let Some(v) = master.volume {
                        self.engine.set_master_volume(v);
                    }
                    ui.separator();
                    let inputs = self.snapshot.inputs.clone();
                    for info in inputs.iter().filter(|i| i.has_audio) {
                        let highlight = if mixer.program == Some(info.id) {
                            Some(color::program())
                        } else if mixer.preview == Some(info.id) {
                            Some(color::preview())
                        } else {
                            None
                        };
                        let a = strip(
                            ui,
                            &format!("{} {}", info.number, info.title),
                            info.levels,
                            info.volume,
                            Some(info.muted),
                            Some(info.audio_follow_video),
                            highlight,
                        );
                        if let Some(v) = a.volume {
                            let _ = self.engine.set_volume(info.id, v);
                        }
                        if a.toggle_mute {
                            let _ = self.engine.set_muted(info.id, !info.muted);
                        }
                        if a.toggle_follow {
                            let _ = self
                                .engine
                                .set_audio_follow_video(info.id, !info.audio_follow_video);
                        }
                    }
                });
            });
    }
}
