//! Configurações de Gravação.

use egui::{ComboBox, Grid, RichText, vec2};
use sintonia_engine::core::settings::{EncoderPreset, RecordingContainer, RecordingSettings};

use crate::app::SintoniaApp;
use crate::theme::color;

pub(crate) struct RecordingDialog {
    draft: RecordingSettings,
    dir_text: String,
}

impl RecordingDialog {
    pub(crate) fn new(draft: RecordingSettings) -> Self {
        let dir_text = draft.directory.display().to_string();
        Self { draft, dir_text }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new("Configurações de Gravação")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .show(ctx, |ui| {
                Grid::new("rec_grid")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Pasta");
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.dir_text).desired_width(280.0),
                            );
                            if ui.button("Procurar…").clicked()
                                && let Some(dir) = rfd::FileDialog::new()
                                    .set_title("Pasta de gravação")
                                    .set_directory(&self.draft.directory)
                                    .pick_folder()
                            {
                                self.dir_text = dir.display().to_string();
                            }
                            if crate::widgets::icon_button(
                                ui,
                                crate::icons::Icon::Folder,
                                "Abrir pasta",
                                None,
                            )
                            .clicked()
                            {
                                let dir = std::path::PathBuf::from(&self.dir_text);
                                let _ = std::fs::create_dir_all(&dir);
                                crate::platform::open_folder(&dir);
                            }
                        });
                        ui.end_row();

                        ui.label("Formato");
                        ComboBox::from_id_salt("container")
                            .width(320.0)
                            .selected_text(self.draft.container.label())
                            .show_ui(ui, |ui| {
                                for c in RecordingContainer::ALL {
                                    ui.selectable_value(&mut self.draft.container, c, c.label());
                                }
                            });
                        ui.end_row();

                        let enc = &mut self.draft.encoder;
                        ui.label("Bitrate de vídeo");
                        ui.add(
                            egui::DragValue::new(&mut enc.video_bitrate_kbps)
                                .range(1_000..=100_000)
                                .speed(100)
                                .suffix(" kbps"),
                        );
                        ui.end_row();

                        ui.label("Bitrate de áudio");
                        ui.add(
                            egui::DragValue::new(&mut enc.audio_bitrate_kbps)
                                .range(96..=320)
                                .suffix(" kbps"),
                        );
                        ui.end_row();

                        ui.label("Preset (x264)");
                        ComboBox::from_id_salt("rec_preset")
                            .selected_text(enc.preset.x264_name())
                            .show_ui(ui, |ui| {
                                for p in EncoderPreset::ALL {
                                    ui.selectable_value(&mut enc.preset, p, p.x264_name());
                                }
                            });
                        ui.end_row();

                        ui.label("Encoder");
                        ui.checkbox(
                            &mut enc.hardware,
                            "Usar encoder de hardware quando disponível",
                        );
                        ui.end_row();
                    });
                ui.label(
                    RichText::new(
                        "Os arquivos são nomeados como \"Sintonia AAAA-MM-DD HH-MM-SS\".",
                    )
                    .small()
                    .color(color::text_dim()),
                );
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("Fechar").min_size(vec2(80.0, 26.0)))
                        .clicked()
                    {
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
                        self.draft.directory = std::path::PathBuf::from(self.dir_text.trim());
                        let draft = self.draft.clone();
                        match app.engine.update_settings(|s| s.recording = draft) {
                            Ok(()) => {
                                app.toasts.info("Configurações de gravação salvas.");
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
