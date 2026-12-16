//! Janela MultiCorder (engrenagem ao lado do botão): quais entradas gravar,
//! formato, qualidade e pasta. Cada entrada marcada vira um arquivo.

use std::path::PathBuf;

use egui::{
    ComboBox, CornerRadius, Grid, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use sintonia_engine::core::settings::{
    MultiCorderSettings, RECORD_QUALITY_PRESETS, RecordingContainer,
};
use sintonia_engine::core::state::InputKind;
use sintonia_engine::core::time::format_hms;

use super::unsaved::CloseStep;
use super::{
    advanced_quality, encoder_combo, field_label, primary_button, quality_combo, secondary_button,
    section,
};
use crate::app::SintoniaApp;
use crate::icons::{Icon, kind_icon};
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{checkbox, icon_button, icon_label};

/// Um cartão da grade de entradas.
struct Card<'a> {
    title: String,
    subtitle: String,
    texture: Option<&'a egui::TextureHandle>,
    icon: Icon,
    output: bool,
}

pub(crate) struct MultiCorderDialog {
    draft: MultiCorderSettings,
    dir_text: String,
    advanced: bool,
    picker: crate::picker::Picker,
    /// Como estava ao abrir (para saber se há mudanças no X).
    saved: MultiCorderSettings,
    /// Pergunta "Salvar as mudanças?" aberta.
    asking: bool,
}

impl MultiCorderDialog {
    pub(crate) fn new(draft: MultiCorderSettings) -> Self {
        let dir_text = draft.directory.display().to_string();
        Self {
            saved: draft.clone(),
            draft,
            dir_text,
            advanced: false,
            picker: crate::picker::Picker::default(),
            asking: false,
        }
    }

    /// O rascunho com a pasta digitada.
    fn current(&self) -> MultiCorderSettings {
        let mut draft = self.draft.clone();
        draft.directory = PathBuf::from(self.dir_text.trim());
        draft
    }

    fn save(&mut self, app: &mut SintoniaApp) -> bool {
        self.draft = self.current();
        let draft = self.draft.clone();
        match app.engine.update_settings(|s| s.multicorder = draft) {
            Ok(()) => {
                app.toasts.info("MultiCorder salvo.");
                true
            }
            Err(e) => {
                app.toasts.error(format!("Falha ao salvar: {e}"));
                false
            }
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
        .centered(
            ctx,
            egui::Id::unique("janela-multicorder"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([760.0, 0.0])
        .show(ctx, |ui| {
            self.body(ui, app);
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        let changed = self.current() != self.saved;
        match super::unsaved::close_step(ctx, "MultiCorder", !open, changed, &mut self.asking) {
            CloseStep::Close => return false,
            CloseStep::Save if self.save(app) => return false,
            CloseStep::Save | CloseStep::Open => {}
        }
        keep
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
        ui.add_space(12.0);
        kit::column_header(
            ui,
            "ENTRADAS PARA GRAVAR",
            Some(self.draft.inputs.len() + usize::from(self.draft.include_output)),
        );
        ui.add_space(6.0);
        // Altura das linhas de cartões (até 2 visíveis; mais que isso, rola).
        let cols = 4usize;
        let gap = 10.0;
        let card_w = (ui.available_width() - 12.0 - gap * (cols - 1) as f32) / cols as f32;
        let card_h = (card_w - 12.0) * 9.0 / 16.0 + 52.0 + gap;
        // Só o que é ao vivo: câmeras, Blackmagic, NDI e Stream/URL.
        let live = app
            .snapshot
            .inputs
            .iter()
            .filter(|i| i.kind.multicorder_records())
            .count();
        let rows = (live + 1).div_ceil(cols) as f32;
        let height = (rows * card_h).min(2.0 * card_h + 20.0);
        ScrollArea::vertical()
            .id_salt("mc-entradas")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let recording: Vec<String> = app
                    .snapshot
                    .multicorder
                    .iter()
                    .map(|(t, _)| t.clone())
                    .collect();
                let elapsed = app
                    .snapshot
                    .multicorder
                    .iter()
                    .find_map(|(_, i)| i.state.elapsed());
                let w = card_w;
                let mut cards: Vec<Card<'_>> = app
                    .snapshot
                    .inputs
                    .iter()
                    .filter(|i| i.kind.multicorder_records())
                    .map(|i| Card {
                        title: i.title.clone(),
                        subtitle: format!("{} · {}", i.number, i.kind.label()),
                        texture: (i.has_video || i.kind == InputKind::Title)
                            .then(|| app.textures.thumb(i.id))
                            .flatten(),
                        icon: kind_icon(i.kind),
                        output: false,
                    })
                    .collect();
                cards.push(Card {
                    title: "Output".into(),
                    subtitle: "como vai ao ar, com overlays".into(),
                    texture: app.textures.program(),
                    icon: Icon::Broadcast,
                    output: true,
                });
                for row in cards.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for card in row {
                            let on = if card.output {
                                self.draft.include_output
                            } else {
                                self.draft.inputs.contains(&card.title)
                            };
                            let rec = running && recording.contains(&card.title);
                            if self.input_card(ui, w, card, on, rec, elapsed) && !running {
                                if card.output {
                                    self.draft.include_output = !on;
                                } else if on {
                                    self.draft.inputs.retain(|t| *t != card.title);
                                } else {
                                    self.draft.inputs.push(card.title.clone());
                                }
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });
        if live == 0 {
            ui.label(
                RichText::new(
                    "Aqui só aparecem entradas ao vivo (Câmera, Blackmagic, NDI, Stream / URL). \
                     Adicione uma em Adicionar Entrada para gravá-la em separado.",
                )
                .size(12.0)
                .color(color::text_dim()),
            );
        }
        if running {
            ui.label(
                RichText::new("Gravando: para mudar as entradas, pare o MultiCorder.")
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
        if self.advanced {
            ui.add_space(8.0);
            advanced_quality(ui, "mc-avancado", &mut self.draft.encoder);
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Nome dos arquivos: data e hora + número e nome da entrada. Cada entrada \
                 usa o processador para codificar: com muitas câmeras, prefira o encoder da \
                 placa de vídeo e um disco SSD.",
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

    /// Cartão de uma entrada: miniatura, marca de escolhida e selo REC. Retorna
    /// verdadeiro se foi clicado.
    fn input_card(
        &self,
        ui: &mut Ui,
        w: f32,
        card: &Card<'_>,
        on: bool,
        rec: bool,
        elapsed: Option<std::time::Duration>,
    ) -> bool {
        let thumb_h = (w - 12.0) * 9.0 / 16.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, thumb_h + 52.0), Sense::click());
        let painter = ui.painter_at(rect.expand(2.0));
        let fill = if resp.hovered() {
            color::button_hover()
        } else {
            color::bg()
        };
        painter.rect_filled(rect, CornerRadius::same(kit::CARD_RADIUS), fill);
        painter.rect_stroke(
            rect,
            CornerRadius::same(kit::CARD_RADIUS),
            if on {
                Stroke::new(1.5, color::selected())
            } else {
                Stroke::new(1.0, color::border())
            },
            StrokeKind::Inside,
        );
        let thumb = Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(w - 12.0, thumb_h));
        kit::video_thumb(ui, thumb, card.texture, None, card.icon);
        // Marca de escolhida (canto do vídeo).
        let mark = pos2(thumb.max.x - 13.0, thumb.min.y + 13.0);
        if on {
            painter.circle_filled(mark, 10.0, color::selected());
            Icon::Check.paint(
                &painter,
                Rect::from_center_size(mark, vec2(12.0, 12.0)),
                color::on_color(),
            );
        } else {
            painter.circle_filled(mark, 10.0, color::well().gamma_multiply(0.8));
            painter.circle_stroke(mark, 10.0, Stroke::new(1.5, color::text_dim()));
        }
        if rec {
            let text = match elapsed {
                Some(t) => format!("REC {}", format_hms(t)),
                None => "REC".into(),
            };
            kit::paint_chip(
                &painter,
                pos2(thumb.min.x + 6.0, thumb.min.y + 14.0),
                &text,
                color::program(),
            );
        }
        crate::widgets::paint_fit_text(
            &painter,
            pos2(rect.min.x + 10.0, thumb.max.y + 15.0),
            egui::Align2::LEFT_CENTER,
            card.title.clone(),
            theme::forte(12.5),
            color::text(),
            w - 20.0,
        );
        crate::widgets::paint_fit_text(
            &painter,
            pos2(rect.min.x + 10.0, thumb.max.y + 33.0),
            egui::Align2::LEFT_CENTER,
            card.subtitle.clone(),
            egui::FontId::proportional(11.0),
            color::text_dim(),
            w - 20.0,
        );
        resp.on_hover_text(if on {
            "Marcada: clique para não gravar"
        } else {
            "Clique para gravar esta entrada"
        })
        .clicked()
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let n = self.draft.inputs.len() + usize::from(self.draft.include_output);
            let kbps = u64::from(
                self.draft.encoder.video_bitrate_kbps + self.draft.encoder.audio_bitrate_kbps,
            );
            let gb_hour = kbps as f64 * 1000.0 / 8.0 * 3600.0 / 1e9 * n as f64;
            icon_label(ui, Icon::Disk, 16.0, color::text_dim());
            ui.label(
                RichText::new(
                    format!(
                        "{} · cerca de {gb_hour:.1} GB por hora",
                        crate::widgets::plural(n, "arquivo", "arquivos")
                    )
                    .replace('.', ","),
                )
                .color(color::text_dim()),
            );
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
