//! Configurações gerais, Sobre e Atalhos.

use egui::{ComboBox, Grid, RichText, vec2};
use sintonia_engine::Diagnostics;
use sintonia_engine::core::settings::Settings;
use sintonia_engine::core::{TransitionConfig, TransitionKind, VideoFormat};

use crate::app::SintoniaApp;
use crate::theme::color;

pub(crate) struct GeneralDialog {
    video: VideoFormat,
    quick_play: TransitionConfig,
    ftb_ms: u32,
}

impl GeneralDialog {
    pub(crate) fn new(settings: &Settings) -> Self {
        Self {
            video: settings.video,
            quick_play: settings.quick_play,
            ftb_ms: settings.ftb_duration_ms,
        }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new("Configurações")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                Grid::new("general_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Formato de vídeo");
                        ComboBox::from_id_salt("video_format")
                            .width(200.0)
                            .selected_text(self.video.label())
                            .show_ui(ui, |ui| {
                                for f in VideoFormat::PRESETS {
                                    ui.selectable_value(&mut self.video, f, f.label());
                                }
                            });
                        ui.end_row();

                        ui.label("Quick Play");
                        ui.horizontal(|ui| {
                            ComboBox::from_id_salt("qp_kind")
                                .selected_text(self.quick_play.kind.label())
                                .show_ui(ui, |ui| {
                                    for k in TransitionKind::ALL {
                                        ui.selectable_value(&mut self.quick_play.kind, k, k.label());
                                    }
                                });
                            ui.add(
                                egui::DragValue::new(&mut self.quick_play.duration_ms)
                                    .range(0..=10_000)
                                    .speed(10)
                                    .suffix(" ms"),
                            );
                        });
                        ui.end_row();

                        ui.label("Fade To Black");
                        ui.add(
                            egui::DragValue::new(&mut self.ftb_ms)
                                .range(0..=10_000)
                                .speed(10)
                                .suffix(" ms"),
                        );
                        ui.end_row();
                    });
                if self.video != app.engine.format() {
                    ui.label(
                        RichText::new("Atenção: o novo formato de vídeo será aplicado ao reiniciar o Sintonia Stream.")
                            .color(color::warning()),
                    );
                }
                ui.add_space(6.0);
                egui::CollapsingHeader::new("Diagnóstico").show(ui, |ui| {
                    diagnostics_grid(ui, app.engine.diagnostics());
                });
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new("Fechar").min_size(vec2(80.0, 26.0))).clicked() {
                        keep = false;
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Salvar").strong())
                                .fill(color::preview().gamma_multiply(0.8))
                                .min_size(vec2(80.0, 26.0)),
                        )
                        .clicked()
                    {
                        let (video, qp, ftb) = (self.video, self.quick_play, self.ftb_ms);
                        match app.engine.update_settings(|s| {
                            s.video = video;
                            s.quick_play = qp;
                            s.ftb_duration_ms = ftb;
                        }) {
                            Ok(()) => {
                                app.toasts.info("Configurações salvas.");
                                keep = false;
                            }
                            Err(e) => app.toasts.error(format!("Falha ao salvar: {e}")),
                        }
                    }
                });
            });
        open && keep
    }
}

fn diagnostics_grid(ui: &mut egui::Ui, d: &Diagnostics) {
    Grid::new("diag")
        .num_columns(2)
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            ui.label("GStreamer");
            ui.label(&d.gstreamer_version);
            ui.end_row();
            ui.label("Encoders de vídeo");
            ui.label(d.video_encoders.join("\n"));
            ui.end_row();
            ui.label("Encoders de áudio");
            ui.label(d.audio_encoders.join("\n"));
            ui.end_row();
            ui.label("Plugins ausentes");
            if d.missing_elements.is_empty() {
                ui.label(RichText::new("nenhum").color(color::preview()));
            } else {
                ui.label(RichText::new(d.missing_elements.join(", ")).color(color::warning()));
            }
            ui.end_row();
        });
}

pub(crate) fn about_window(ctx: &egui::Context, open: &mut bool, d: &Diagnostics) {
    egui::Window::new("Sobre")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(icone) = crate::theme::textura_marca(ui.ctx()) {
                    ui.add(
                        egui::Image::new(&icone)
                            .fit_to_exact_size(egui::Vec2::splat(44.0))
                            .corner_radius(10.0),
                    );
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("Sintonia").font(crate::theme::titulo(22.0)));
                    ui.label(RichText::new("Stream").color(color::text_faint()));
                });
            });
            ui.label(format!("Versão {}", sintonia_engine::core::VERSION));
            ui.label("Software de produção de vídeo ao vivo — Rust + GStreamer.");
            ui.add_space(6.0);
            diagnostics_grid(ui, d);
        });
}

pub(crate) fn shortcuts_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Atalhos de teclado")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            Grid::new("shortcuts")
                .num_columns(2)
                .spacing([20.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for (key, action) in [
                        ("1 … 9", "Coloca a entrada N no Preview"),
                        ("Espaço", "Quick Play (transição padrão)"),
                        ("Enter", "Cut"),
                        ("F", "Fade To Black"),
                        ("P", "Play/Pause da entrada no Preview"),
                        ("Duplo clique no Preview", "Quick Play"),
                        ("Arrastar arquivos", "Adiciona entradas"),
                    ] {
                        ui.label(RichText::new(key).monospace().strong());
                        ui.label(action);
                        ui.end_row();
                    }
                });
        });
}
