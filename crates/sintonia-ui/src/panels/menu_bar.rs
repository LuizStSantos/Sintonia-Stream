//! Barra superior: marca, menus e indicadores de "no ar".

use egui::{RichText, Ui, ViewportCommand};

use crate::app::SintoniaApp;
use crate::theme::color;
use crate::widgets::indicator;

impl SintoniaApp {
    /// Marca do Sintonia: ícone + "Sintonia" em Space Grotesk + subtítulo,
    /// igual à do Sintonia Teleprompter.
    fn brand_mark(&self, ui: &mut Ui, size: f32) {
        ui.horizontal(|ui| {
            if let Some(texture) = &self.brand {
                ui.add(
                    egui::Image::new(texture)
                        .fit_to_exact_size(egui::Vec2::splat(size))
                        .corner_radius(size * 0.22),
                );
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new("Sintonia")
                        .font(crate::theme::titulo(size * 0.48))
                        .color(color::text()),
                );
                ui.label(
                    RichText::new("Stream")
                        .size(size * 0.32)
                        .color(color::text_faint()),
                );
            });
        });
    }

    pub(crate) fn menu_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            self.brand_mark(ui, 34.0);
            ui.add_space(14.0);

            ui.menu_button("Arquivo", |ui| {
                if ui.button("Adicionar entrada…").clicked() {
                    ui.close();
                    self.pick_files();
                }
                if ui.button("Abrir pasta de gravações").clicked() {
                    ui.close();
                    let dir = self.engine.settings().recording.directory;
                    let _ = std::fs::create_dir_all(&dir);
                    crate::platform::open_folder(&dir);
                }
                ui.separator();
                if ui.button("Sair").clicked() {
                    ui.close();
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
            });
            ui.menu_button("Configurações", |ui| {
                if ui.button("Geral…").clicked() {
                    ui.close();
                    self.open_general_dialog();
                }
                if ui.button("Transmissão…").clicked() {
                    ui.close();
                    self.open_stream_dialog();
                }
                if ui.button("Gravação…").clicked() {
                    ui.close();
                    self.open_recording_dialog();
                }
            });
            ui.menu_button("Exibir", |ui| {
                ui.checkbox(&mut self.show_audio_mixer, "Mixer de áudio");
                ui.checkbox(&mut self.light_theme, "Tema claro");
            });
            ui.menu_button("Ajuda", |ui| {
                if ui.button("Atalhos de teclado").clicked() {
                    ui.close();
                    self.dialogs.shortcuts = true;
                }
                if ui.button("Sobre").clicked() {
                    ui.close();
                    self.dialogs.about = true;
                }
            });

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let recording = self.snapshot.recording.state.is_active();
                let streaming = self.snapshot.streams.iter().any(|s| s.state.is_active());
                let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
                let on_air = |active: bool| {
                    if active && blink {
                        color::program()
                    } else if active {
                        color::program().gamma_multiply(0.6)
                    } else {
                        color::text_faint()
                    }
                };
                let text_color = |active: bool| {
                    if active {
                        color::text()
                    } else {
                        color::text_dim()
                    }
                };
                indicator(ui, "REC", on_air(recording), text_color(recording));
                ui.add_space(10.0);
                indicator(ui, "AO VIVO", on_air(streaming), text_color(streaming));
                ui.add_space(12.0);
                ui.label(
                    RichText::new(self.engine.format().label())
                        .color(color::text_dim())
                        .small(),
                );
            });
        });
    }
}
