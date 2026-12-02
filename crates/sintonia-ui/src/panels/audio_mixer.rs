//! Mixer de áudio: Master (com loudness) + um canal por entrada com áudio.
//! Pode ser minimizado para uma coluna fina só com o master.

use egui::{RichText, ScrollArea, Sense, Ui, vec2};
use sintonia_engine::core::InputId;
use sintonia_engine::core::audio::linear_to_db;
use sintonia_engine::core::loudness::format_db;

use crate::app::SintoniaApp;
use crate::dialogs::{SettingsPage, loudness_color, paint_loudness_bar};
use crate::icons::Icon;
use crate::menu::{MenuItem, menu_header, menu_spacing, menu_toggle};
use crate::theme::{self, color};
use crate::widgets::{icon_button, paint_vertical_meter};

const STRIP_W: f32 = 60.0;
const MASTER_W: f32 = 112.0;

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

fn fader(ui: &mut Ui, volume: f32, height: f32) -> Option<f32> {
    let mut v = volume;
    ui.spacing_mut().slider_width = height;
    let r = ui.add(
        egui::Slider::new(&mut v, 0.0..=2.0)
            .vertical()
            .show_value(false),
    );
    r.changed().then_some(v)
}

/// Botão "A" do canal: áudio automático próprio ou o de quem usa este áudio.
#[derive(Clone, Copy)]
enum Follow<'a> {
    /// Liga/desliga pelo próprio canal.
    Own(bool),
    /// Usado por outras entradas (números delas): segue sempre o vídeo delas.
    Users(&'a str),
}

fn strip(
    ui: &mut Ui,
    title: &str,
    levels: [f32; 2],
    volume: f32,
    muted: bool,
    follow: Follow<'_>,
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
        let fader_h = (ui.available_height() - 62.0).clamp(50.0, 260.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let (meter, _) = ui.allocate_exact_size(vec2(16.0, fader_h), Sense::hover());
            paint_vertical_meter(ui, meter, levels);
            actions.volume = fader(ui, volume, fader_h);
        });
        ui.label(RichText::new(db_text(volume)).monospace().size(10.5));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let m = egui::Button::new(RichText::new("M").size(11.0)).min_size(vec2(26.0, 18.0));
            let m = if muted { m.fill(color::program()) } else { m };
            if ui.add(m).on_hover_text("Silenciar").clicked() {
                actions.toggle_mute = true;
            }
            let a = egui::Button::new(RichText::new("A").size(11.0)).min_size(vec2(26.0, 18.0));
            let a = if matches!(follow, Follow::Own(false)) {
                a
            } else {
                a.fill(color::preview().gamma_multiply(0.8))
            };
            if let Follow::Users(users) = follow {
                ui.add(a).on_hover_text(format!(
                    "Segue as entradas {users}: toca enquanto qualquer uma delas está no \
                     Output (trocar entre elas não corta o som)"
                ));
            } else {
                if ui
                    .add(a)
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
    /// Botão de fone: liga/desliga a saída de áudio no computador.
    fn monitor_button(&mut self, ui: &mut Ui) {
        let m = self.snapshot.monitor.clone();
        let fill = if m.error.is_some() && m.enabled {
            Some(color::warning())
        } else if m.enabled {
            Some(color::preview().gamma_multiply(0.85))
        } else {
            None
        };
        let tip = match (&m.error, m.enabled) {
            (_, false) => "Ouvir no computador: desligado (clique para ligar)".to_owned(),
            (Some(e), true) => format!("Problema na saída de áudio ({}): {e}", m.device),
            (None, true) => format!("Ouvindo no computador: {}", m.device),
        };
        let response = icon_button(ui, Icon::Headphones, &tip, fill);
        if response.clicked()
            && let Err(e) = self.engine.set_monitor_enabled(!m.enabled)
        {
            self.toasts.error(format!("Saída de áudio: {e}"));
        }
        response.context_menu(|ui| {
            menu_spacing(ui);
            menu_header(ui, &format!("Saída: {}", m.device));
            let mut enabled = m.enabled;
            if menu_toggle(ui, &mut enabled, "Ouvir no computador").changed()
                && let Err(e) = self.engine.set_monitor_enabled(enabled)
            {
                self.toasts.error(format!("Saída de áudio: {e}"));
            }
            if MenuItem::new("Escolher dispositivo…")
                .icon(Icon::Gear)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_settings(SettingsPage::Audio);
            }
        });
    }

    pub(crate) fn audio_mixer(&mut self, ui: &mut Ui) {
        // Trilho dos faders no tom escuro dos medidores: visível também no cartão do Master.
        ui.visuals_mut().widgets.inactive.bg_fill = color::well();
        let l = self.snapshot.mixer.loudness;
        ui.horizontal(|ui| {
            let wide = ui.available_width() >= 340.0;
            ui.add(
                egui::Label::new(
                    RichText::new("MIXER DE ÁUDIO")
                        .small()
                        .strong()
                        .color(color::text_dim()),
                )
                .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::PanelCollapse, "Minimizar o mixer de áudio", None)
                    .clicked()
                {
                    self.mixer_collapsed = true;
                }
                self.monitor_button(ui);
                if wide && let Some(cfg) = l.config {
                    let chip = format!(
                        "{} {} {}",
                        cfg.standard.label(),
                        format_db(Some(cfg.target.integrated_lufs)),
                        cfg.standard.unit()
                    );
                    if ui
                        .add(egui::Button::new(RichText::new(chip).small()).frame(false))
                        .on_hover_text("Padrão de loudness do master — clique para configurar")
                        .clicked()
                    {
                        self.open_settings(SettingsPage::Audio);
                    }
                }
            });
        });
        ui.separator();
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    self.master_strip(ui);
                    ui.add_space(2.0);
                    ui.add(egui::Separator::default().vertical().spacing(0.0));
                    ui.add_space(2.0);
                    let mixer = self.snapshot.mixer.clone();
                    let inputs = self.snapshot.inputs.clone();
                    // Câmera com o áudio de outra entrada não tem canal: o som dela
                    // está no canal do microfone, que segue todas as câmeras dele.
                    for info in inputs
                        .iter()
                        .filter(|i| i.has_audio && i.audio_from.is_none())
                    {
                        let is = |id: Option<InputId>| {
                            id.is_some_and(|id| id == info.id || info.audio_users.contains(&id))
                        };
                        let highlight = if is(mixer.program) {
                            Some(color::program())
                        } else if is(mixer.preview) {
                            Some(color::preview())
                        } else {
                            None
                        };
                        let users = info
                            .audio_users
                            .iter()
                            .filter_map(|u| inputs.iter().find(|i| i.id == *u))
                            .map(|i| i.number.to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let a = strip(
                            ui,
                            &format!("{} {}", info.number, info.title),
                            info.levels,
                            info.volume,
                            info.muted,
                            if users.is_empty() {
                                Follow::Own(info.audio_follow_video)
                            } else {
                                Follow::Users(&users)
                            },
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

    /// Canal Master: pico, loudness de curto prazo com a faixa do alvo, fader e leituras.
    fn master_strip(&mut self, ui: &mut Ui) {
        let mixer = self.snapshot.mixer.clone();
        let l = mixer.loudness;
        let lufs_meter = self.engine.settings().audio.master_meter_lufs;
        egui::Frame::new()
            .fill(color::panel_2())
            .corner_radius(7)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(MASTER_W);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("MASTER")
                                .small()
                                .strong()
                                .color(color::accent()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("LUFS").size(10.0))
                                        .min_size(vec2(34.0, 16.0)),
                                )
                                .on_hover_text("Abrir o painel de loudness do master")
                                .clicked()
                            {
                                self.dialogs.loudness = true;
                            }
                        });
                    });
                    let h = (ui.available_height() - 64.0).clamp(50.0, 260.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (meter, _) = ui.allocate_exact_size(vec2(16.0, h), Sense::hover());
                        paint_vertical_meter(ui, meter, mixer.master_levels);
                        if lufs_meter {
                            let (bar, _) = ui.allocate_exact_size(vec2(10.0, h), Sense::hover());
                            let target = l
                                .config
                                .map(|c| (c.target.integrated_lufs, c.target.tolerance_lu));
                            paint_loudness_bar(ui, bar, l.short_term, target);
                        }
                        if let Some(v) = fader(ui, mixer.master_volume, h) {
                            self.engine.set_master_volume(v);
                        }
                    });
                    if lufs_meter {
                        let c = loudness_color(l.in_target());
                        ui.label(
                            RichText::new(format!("I {}", format_db(l.integrated)))
                                .font(egui::FontId::monospace(12.5))
                                .color(c),
                        );
                        ui.label(
                            RichText::new(format!("LUFS · TP {}", format_db(l.true_peak_dbtp)))
                                .monospace()
                                .size(10.0)
                                .color(color::text_dim()),
                        );
                    } else {
                        ui.label(
                            RichText::new(db_text(mixer.master_volume))
                                .monospace()
                                .size(10.5),
                        );
                    }
                    let m = egui::Button::new(RichText::new("Mudo").size(11.0))
                        .min_size(vec2(MASTER_W, 18.0));
                    let m = if mixer.master_muted {
                        m.fill(color::program())
                    } else {
                        m
                    };
                    if ui.add(m).clicked() {
                        self.engine.set_master_muted(!mixer.master_muted);
                    }
                });
            });
    }

    /// Mixer minimizado: só o master, o loudness integrado e o botão de abrir.
    pub(crate) fn audio_mixer_collapsed(&mut self, ui: &mut Ui) {
        let mixer = self.snapshot.mixer.clone();
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if icon_button(ui, Icon::PanelExpand, "Abrir o mixer de áudio", None).clicked() {
                self.mixer_collapsed = false;
            }
            self.monitor_button(ui);
            ui.label(
                RichText::new("MST")
                    .size(10.0)
                    .strong()
                    .color(color::accent()),
            );
            let h = (ui.available_height() - 26.0).max(40.0);
            let (meter, response) = ui.allocate_exact_size(vec2(18.0, h), Sense::click());
            paint_vertical_meter(ui, meter, mixer.master_levels);
            if response
                .on_hover_text("Painel de loudness do master")
                .clicked()
            {
                self.dialogs.loudness = true;
            }
            let l = mixer.loudness;
            let short = l
                .integrated
                .map_or("—".to_owned(), |v| format!("{:.0}", v).replace('-', "−"));
            ui.label(
                RichText::new(short)
                    .font(theme::forte(11.0))
                    .color(loudness_color(l.in_target())),
            );
        });
    }
}
