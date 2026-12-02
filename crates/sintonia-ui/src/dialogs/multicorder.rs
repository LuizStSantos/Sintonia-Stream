//! Janela MultiCorder (engrenagem ao lado do botão): quais entradas gravar,
//! formato, qualidade e pasta. Cada entrada marcada vira um arquivo.

use std::path::PathBuf;

use egui::{ComboBox, Grid, RichText, ScrollArea, Ui, vec2};
use sintonia_engine::core::settings::{
    MultiCorderSettings, RECORD_QUALITY_PRESETS, RecordingContainer,
};

use super::{
    advanced_quality, encoder_combo, field_label, primary_button, quality_combo, secondary_button,
    section,
};
use crate::app::SintoniaApp;
use crate::icons::{Icon, kind_icon};
use crate::theme::{self, color};
use crate::widgets::{checkbox, icon_button, icon_label};

pub(crate) struct MultiCorderDialog {
    draft: MultiCorderSettings,
    dir_text: String,
    advanced: bool,
    picker: crate::picker::Picker,
}

impl MultiCorderDialog {
    pub(crate) fn new(draft: MultiCorderSettings) -> Self {
        let dir_text = draft.directory.display().to_string();
        Self {
            draft,
            dir_text,
            advanced: false,
            picker: crate::picker::Picker::default(),
        }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new(
            RichText::new("MultiCorder")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-multicorder"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([720.0, 0.0])
        .show(ctx, |ui| {
            self.body(ui, app);
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        open && keep
    }

    fn body(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let running = !app.snapshot.multicorder.is_empty();
        ui.label(
            RichText::new(
                "Grava cada entrada marcada num arquivo separado, com o sinal cru dela \
                 (sem transições, overlays nem volume) — além da gravação normal. Útil \
                 para editar depois com cada câmera em separado.",
            )
            .color(color::text_dim()),
        );
        ui.add_space(10.0);
        section(ui, "ENTRADAS");
        ui.add_space(4.0);
        ScrollArea::vertical()
            .id_salt("mc-entradas")
            .max_height(190.0)
            .min_scrolled_height(160.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if running {
                    ui.disable();
                }
                for info in &app.snapshot.inputs {
                    let mut on = self.draft.inputs.contains(&info.title);
                    ui.horizontal(|ui| {
                        icon_label(ui, kind_icon(info.kind), 14.0, color::text_dim());
                        let label = format!("{} · {}", info.number, info.title);
                        if checkbox(ui, &mut on, &label).changed() {
                            if on {
                                self.draft.inputs.push(info.title.clone());
                            } else {
                                self.draft.inputs.retain(|t| *t != info.title);
                            }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    icon_label(ui, Icon::Broadcast, 14.0, color::text_dim());
                    checkbox(
                        ui,
                        &mut self.draft.include_output,
                        "Output (como vai ao ar, com overlays)",
                    );
                });
            });
        if running {
            ui.label(
                RichText::new("Para mudar as entradas, pare o MultiCorder.")
                    .size(12.0)
                    .color(color::warning()),
            );
        }

        super::divider(ui);
        section(ui, "ARQUIVOS");
        let format = app.engine.format();
        let choices = app.engine.diagnostics().video_encoder_choices.clone();
        let field_w = ui.available_width() - 150.0;
        Grid::new("mc-arquivos")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                field_label(ui, "Formato");
                ComboBox::from_id_salt("mc-formato")
                    .width(200.0)
                    .selected_text(self.draft.container.extension().to_uppercase())
                    .show_ui(ui, |ui| {
                        for c in RecordingContainer::ALL {
                            ui.selectable_value(
                                &mut self.draft.container,
                                c,
                                format!("{} — {}", c.extension().to_uppercase(), c.hint()),
                            );
                        }
                    });
                ui.end_row();
                field_label(ui, "Qualidade");
                if quality_combo(
                    ui,
                    "mc-qualidade",
                    &mut self.draft.encoder,
                    &RECORD_QUALITY_PRESETS,
                    &format,
                    field_w,
                ) {
                    self.advanced = !self.advanced;
                }
                ui.end_row();
                if self.advanced {
                    ui.label("");
                    advanced_quality(ui, "mc-avancado", &mut self.draft.encoder);
                    ui.end_row();
                }
                field_label(ui, "Encoder");
                encoder_combo(ui, "mc-encoder", &mut self.draft.encoder, &choices, field_w);
                ui.end_row();
                field_label(ui, "Pasta");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dir_text)
                            .font(egui::FontId::monospace(12.5))
                            .desired_width(field_w - 140.0),
                    );
                    if let Some(dir) = self.picker.take().and_then(|d| d.into_iter().next()) {
                        self.dir_text = dir.display().to_string();
                    }
                    if ui
                        .add_enabled(
                            !self.picker.busy(),
                            egui::Button::new("Procurar…").min_size(vec2(90.0, 26.0)),
                        )
                        .clicked()
                    {
                        let start = self.draft.directory.clone();
                        self.picker
                            .pick_folder(ui.ctx(), "Pasta do MultiCorder", &start);
                    }
                    if icon_button(ui, Icon::Folder, "Abrir pasta", None).clicked() {
                        let dir = PathBuf::from(self.dir_text.trim());
                        let _ = std::fs::create_dir_all(&dir);
                        crate::platform::open_folder(&dir);
                    }
                });
                ui.end_row();
                field_label(ui, "Dividir");
                ui.horizontal(|ui| {
                    checkbox(ui, &mut self.draft.split_enabled, "Novo arquivo a cada");
                    ui.add_enabled(
                        self.draft.split_enabled,
                        egui::DragValue::new(&mut self.draft.split_minutes).range(1..=720),
                    );
                    ui.label("minutos");
                });
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Nome dos arquivos: data e hora + número e nome da entrada. Cada entrada \
                 usa o processador para codificar: com muitas câmeras, prefira encoder de \
                 hardware e um disco SSD.",
            )
            .size(11.5)
            .color(color::text_dim()),
        );
        if running {
            super::divider(ui);
            section(ui, "GRAVANDO");
            for (title, info) in &app.snapshot.multicorder {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).strong());
                    ui.label(
                        RichText::new(&info.detail)
                            .monospace()
                            .size(11.0)
                            .color(color::text_dim()),
                    );
                });
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let n = self.draft.inputs.len() + usize::from(self.draft.include_output);
            ui.label(
                RichText::new(format!("{n} gravação(ões) ao iniciar")).color(color::text_dim()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() {
                    self.draft.directory = PathBuf::from(self.dir_text.trim());
                    let draft = self.draft.clone();
                    match app.engine.update_settings(|s| s.multicorder = draft) {
                        Ok(()) => {
                            app.toasts.info("MultiCorder salvo.");
                            *keep = false;
                        }
                        Err(e) => app.toasts.error(format!("Falha ao salvar: {e}")),
                    }
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}
