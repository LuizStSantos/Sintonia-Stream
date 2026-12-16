//! Janela Gravação.

use std::path::PathBuf;
use std::time::Instant;

use egui::{Grid, RichText, Ui, vec2};
use sintonia_engine::core::settings::{
    RECORD_QUALITY_PRESETS, RecordingContainer, RecordingSettings,
};

use super::unsaved::CloseStep;
use super::{
    advanced_quality, choice_card, encoder_combo, field_label, primary_button, quality_combo,
    secondary_button, section,
};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{icon_button, icon_label};

pub(crate) struct RecordingDialog {
    draft: RecordingSettings,
    dir_text: String,
    advanced: bool,
    /// (quando mediu, espaço livre) — medido no máximo 1x por segundo.
    free: Option<(Instant, Option<u64>)>,
    /// Escolha de pasta aberta fora da thread da interface.
    picker: crate::picker::Picker,
    /// Gravar também a vertical (fica nas configurações da vertical).
    vertical_record: bool,
    /// Como estava ao abrir (para saber se há mudanças no X).
    saved: (RecordingSettings, bool),
    /// Pergunta "Salvar as mudanças?" aberta.
    asking: bool,
}

impl RecordingDialog {
    pub(crate) fn new(draft: RecordingSettings, vertical_record: bool) -> Self {
        let dir_text = draft.directory.display().to_string();
        Self {
            vertical_record,
            saved: (draft.clone(), vertical_record),
            draft,
            dir_text,
            advanced: false,
            free: None,
            picker: crate::picker::Picker::default(),
            asking: false,
        }
    }

    /// O rascunho com a pasta digitada.
    fn current(&self) -> RecordingSettings {
        let mut draft = self.draft.clone();
        draft.directory = PathBuf::from(self.dir_text.trim());
        draft
    }

    fn changed(&self) -> bool {
        self.current() != self.saved.0 || self.vertical_record != self.saved.1
    }

    fn save(&mut self, app: &mut SintoniaApp) -> bool {
        self.draft = self.current();
        let draft = self.draft.clone();
        let vertical_record = self.vertical_record;
        match app.engine.update_settings(|s| {
            s.recording = draft;
            s.vertical.record = vertical_record;
        }) {
            Ok(()) => {
                app.toasts.info("Configurações de gravação salvas.");
                true
            }
            Err(e) => {
                app.toasts.error(format!("Falha ao salvar: {e}"));
                false
            }
        }
    }

    fn free_space(&mut self) -> Option<u64> {
        if self
            .free
            .as_ref()
            .is_none_or(|(t, _)| t.elapsed().as_secs() >= 1)
        {
            let free = sintonia_engine::free_space(&PathBuf::from(self.dir_text.trim()));
            self.free = Some((Instant::now(), free));
        }
        self.free.as_ref().and_then(|(_, f)| *f)
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new(
            RichText::new("Gravação")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .centered(
            ctx,
            egui::Id::unique("janela-gravacao"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([720.0, 0.0])
        .show(ctx, |ui| {
            self.body(ui, app);
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        let changed = self.changed();
        match super::unsaved::close_step(ctx, "Gravação", !open, changed, &mut self.asking) {
            CloseStep::Close => return false,
            CloseStep::Save if self.save(app) => return false,
            CloseStep::Save | CloseStep::Open => {}
        }
        keep
    }

    fn body(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let format = app.engine.format();
        let choices = app.engine.diagnostics().video_encoder_choices.clone();
        let field_w = ui.available_width() - 150.0;

        section(ui, "ARQUIVO");
        Grid::new("rec_file")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                field_label(ui, "Formato");
                // Alinhado pelo topo: os cartões são mais altos que a linha padrão
                // e, centralizados, invadiam a linha "Pasta".
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let w = (field_w - 12.0) / 3.0;
                    for c in RecordingContainer::ALL {
                        let title = c.extension().to_uppercase();
                        if choice_card(
                            ui,
                            vec2(w, 52.0),
                            &title,
                            None,
                            c.hint(),
                            self.draft.container == c,
                            color::program(),
                        )
                        .clicked()
                        {
                            self.draft.container = c;
                        }
                    }
                });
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
                        self.free = None;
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
                            .pick_folder(ui.ctx(), "Pasta de gravação", &start);
                    }
                    if icon_button(ui, Icon::Folder, "Abrir pasta", None).clicked() {
                        let dir = PathBuf::from(self.dir_text.trim());
                        let _ = std::fs::create_dir_all(&dir);
                        crate::platform::open_folder(&dir);
                    }
                });
                ui.end_row();

                field_label(ui, "Nome do arquivo");
                ui.vertical(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.draft.file_name_template)
                            .font(egui::FontId::monospace(12.5))
                            .desired_width(field_w),
                    );
                    let now = chrono::Local::now();
                    let example = self.draft.render_file_name(
                        &now.format("%Y-%m-%d").to_string(),
                        &now.format("%H-%M-%S").to_string(),
                        1,
                    );
                    ui.label(
                        RichText::new(format!(
                            "Exemplo: {example}.{} · use {{data}}, {{hora}} e {{contador}}",
                            self.draft.container.extension()
                        ))
                        .monospace()
                        .size(11.0)
                        .color(color::text_dim()),
                    );
                });
                ui.end_row();
            });

        super::divider(ui);
        section(ui, "QUALIDADE");
        Grid::new("rec_quality")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                field_label(ui, "Predefinição");
                if quality_combo(
                    ui,
                    "rec_quality_combo",
                    &mut self.draft.encoder,
                    &RECORD_QUALITY_PRESETS,
                    &format,
                    field_w,
                ) {
                    self.advanced = !self.advanced;
                }
                ui.end_row();
                field_label(ui, "Encoder");
                encoder_combo(
                    ui,
                    "rec_encoder",
                    &mut self.draft.encoder,
                    &choices,
                    field_w,
                );
                ui.end_row();
            });
        if self.advanced {
            ui.add_space(8.0);
            advanced_quality(ui, "rec_advanced", &mut self.draft.encoder);
        }

        super::divider(ui);
        section(ui, "OPÇÕES");
        // Recuo sem a linha-guia vertical do `ui.indent` (ficava colada nas caixas).
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: 12,
                right: 0,
                top: 0,
                bottom: 0,
            })
            .show(ui, |ui| {
                crate::widgets::checkbox(
                    ui,
                    &mut self.draft.start_with_stream,
                    "Começar a gravar junto com a transmissão",
                );
                ui.horizontal(|ui| {
                    crate::widgets::checkbox(
                        ui,
                        &mut self.draft.split_enabled,
                        "Dividir em arquivos de",
                    );
                    ui.add_enabled(
                        self.draft.split_enabled,
                        egui::DragValue::new(&mut self.draft.split_minutes).range(1..=720),
                    );
                    ui.label("minutos");
                });
                crate::widgets::checkbox(
                    ui,
                    &mut self.draft.warn_low_disk,
                    "Avisar quando o disco tiver menos de 20 GB livres",
                );
                ui.horizontal(|ui| {
                    crate::widgets::checkbox(ui, &mut self.vertical_record, "Gravar vertical");
                    if self.vertical_record && app.snapshot.vertical.is_none() {
                        ui.label(
                            RichText::new("— ligue a saída vertical em Configurações")
                                .size(12.0)
                                .color(color::warning()),
                        );
                    }
                });
            });

        super::divider(ui);
        section(ui, "CAMADAS DE OVERLAY NA GRAVAÇÃO");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, on) in self.draft.overlays.iter_mut().enumerate() {
                let label = format!("Camada {}", i + 1);
                let icon = if *on { Icon::Check } else { Icon::Close };
                if crate::widgets::labeled_button(
                    ui,
                    Some(icon),
                    &label,
                    vec2(118.0, 32.0),
                    on.then(color::info),
                    true,
                )
                .on_hover_text(if *on {
                    "Entra no arquivo — clique para gravar sem esta camada"
                } else {
                    "Fora do arquivo — clique para gravar com esta camada"
                })
                .clicked()
                {
                    *on = !*on;
                }
            }
        });
        ui.add_space(4.0);
        let off: Vec<String> = self
            .draft
            .overlays
            .iter()
            .enumerate()
            .filter(|(_, on)| !**on)
            .map(|(i, _)| (i + 1).to_string())
            .collect();
        let hint = if off.is_empty() {
            "A gravação sai igual ao Output, com todas as camadas. Desmarque uma camada para \
             gravar sem ela (ex.: o selo AO VIVO só na transmissão)."
                .to_owned()
        } else {
            format!(
                "Gravação limpa: sem {} {}. A transmissão e o Output continuam \
                 com todas. Vale na hora, mesmo gravando.",
                if off.len() == 1 {
                    "a camada"
                } else {
                    "as camadas"
                },
                off.join(", ")
            )
        };
        ui.label(RichText::new(hint).size(12.0).color(if off.is_empty() {
            color::text_dim()
        } else {
            color::info()
        }));
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        let free = self.free_space();
        ui.horizontal(|ui| {
            icon_label(ui, Icon::Disk, 16.0, color::text_dim());
            let text = match free {
                Some(f) => format!(
                    "Livre no disco: {:.0} GB · cerca de {:.0} h nesta qualidade",
                    f as f64 / 1e9,
                    self.draft.hours_for(f)
                ),
                None => "Espaço livre desconhecido".to_owned(),
            };
            ui.label(RichText::new(text).color(color::text_dim()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() && self.save(app) {
                    *keep = false;
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}
