//! Janela Externa (engrenagem ao lado do botão): saída NDI para a rede e saída
//! SDI/HDMI por placa Blackmagic DeckLink, cada uma com as camadas de overlay
//! que leva.

use egui::{Align, ComboBox, Layout, RichText, Ui, vec2};
use sintonia_engine::core::overlay::OVERLAY_CHANNELS;
use sintonia_engine::core::settings::{ExternalSettings, SDI_MODES, sdi_mode_for};

use super::{field_label, primary_button, secondary_button};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::kit;
use crate::theme::{self, color};
use crate::widgets::labeled_button;

const CARD_W: f32 = 372.0;

pub(crate) struct ExternalDialog {
    draft: ExternalSettings,
}

impl ExternalDialog {
    pub(crate) fn new(draft: ExternalSettings) -> Self {
        Self { draft }
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new(
            RichText::new("Saída Externa")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-externa"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([2.0 * CARD_W + 40.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Manda o Output sem compressão para outros equipamentos: pela rede (NDI) \
                     para OBS, vMix, TriCaster e monitores NDI, ou por uma placa Blackmagic \
                     (SDI/HDMI) para telão, gerador de caracteres, gravador ou outra mesa.",
                )
                .color(color::text_dim()),
            );
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.allocate_ui_with_layout(vec2(CARD_W, 0.0), Layout::top_down(Align::Min), |ui| {
                    self.ndi_card(ui, app);
                });
                ui.allocate_ui_with_layout(vec2(CARD_W, 0.0), Layout::top_down(Align::Min), |ui| {
                    self.sdi_card(ui, app);
                });
            });
            super::divider(ui);
            self.footer(ui, app, &mut keep);
        });
        open && keep
    }

    /// Estado da saída `prefix` ("NDI"/"SDI") se a Externa está ligada.
    fn running_state(app: &SintoniaApp, prefix: &str) -> Option<(String, egui::Color32)> {
        let (_, info) = app
            .snapshot
            .external
            .iter()
            .find(|(label, _)| label.starts_with(prefix))?;
        Some(match &info.state {
            sintonia_engine::core::state::OutputState::Running { since } => (
                format!(
                    "NO AR {}",
                    sintonia_engine::core::time::format_hms(since.elapsed())
                ),
                color::program(),
            ),
            sintonia_engine::core::state::OutputState::Error(_) => (
                info.note.clone().unwrap_or_else(|| "ERRO".into()),
                color::warning(),
            ),
            _ => ("LIGANDO".into(), color::warning()),
        })
    }

    fn header(ui: &mut Ui, icon: Icon, title: &str, subtitle: &str, on: &mut bool) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::hover());
            icon.paint(
                ui.painter(),
                r,
                if *on {
                    color::text()
                } else {
                    color::text_faint()
                },
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new(title).font(theme::forte(14.0)));
                ui.label(RichText::new(subtitle).size(11.5).color(color::text_dim()));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (text, fill) = if *on {
                    ("Ligada", Some(color::info()))
                } else {
                    ("Desligada", None)
                };
                if labeled_button(ui, None, text, vec2(96.0, 28.0), fill, true)
                    .on_hover_text("Liga/desliga esta saída quando a Externa estiver no ar")
                    .clicked()
                {
                    *on = !*on;
                }
            });
        });
    }

    /// Botões das camadas de overlay que a saída leva.
    fn layers_row(ui: &mut Ui, layers: &mut [bool; OVERLAY_CHANNELS]) {
        field_label(ui, "Camadas de overlay que saem");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, on) in layers.iter_mut().enumerate() {
                let icon = if *on { Icon::Check } else { Icon::Close };
                if labeled_button(
                    ui,
                    Some(icon),
                    &(i + 1).to_string(),
                    vec2(54.0, 28.0),
                    on.then(color::info),
                    true,
                )
                .on_hover_text(if *on {
                    "Sai nesta saída — clique para tirar só daqui"
                } else {
                    "Não sai nesta saída — clique para incluir"
                })
                .clicked()
                {
                    *on = !*on;
                }
            }
        });
    }

    fn ndi_card(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let running = Self::running_state(app, "NDI");
        kit::card(running.is_some()).show(ui, |ui| {
            ui.set_width(CARD_W - 26.0);
            Self::header(
                ui,
                Icon::Ndi,
                "NDI",
                "pela rede local",
                &mut self.draft.ndi_enabled,
            );
            ui.add_space(10.0);
            if !self.draft.ndi_enabled {
                ui.disable();
            }
            field_label(ui, "Nome na rede");
            ui.add(
                egui::TextEdit::singleline(&mut self.draft.ndi_name)
                    .desired_width(f32::INFINITY)
                    .char_limit(60)
                    .hint_text("Sintonia Stream"),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new("Aparece nos outros programas como \"NOME-DO-PC (nome)\".")
                    .size(11.5)
                    .color(color::text_faint()),
            );
            ui.add_space(8.0);
            Self::layers_row(ui, &mut self.draft.ndi_overlays);
            ui.add_space(8.0);
            if let Some((text, tone)) = running {
                kit::status_pill(ui, &text, tone, tone == color::program());
            } else {
                ui.label(
                    RichText::new("Precisa do NDI Tools (ou NDI Runtime) instalado no computador.")
                        .size(11.5)
                        .color(color::text_faint()),
                );
            }
        });
    }

    fn sdi_card(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        let running = Self::running_state(app, "SDI");
        let auto = sdi_mode_for(&app.engine.format());
        kit::card(running.is_some()).show(ui, |ui| {
            ui.set_width(CARD_W - 26.0);
            Self::header(
                ui,
                Icon::CaptureCard,
                "SDI / HDMI",
                "placa Blackmagic DeckLink",
                &mut self.draft.sdi_enabled,
            );
            ui.add_space(10.0);
            if !self.draft.sdi_enabled {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    field_label(ui, "Saída da placa");
                    ComboBox::from_id_salt("sdi-placa")
                        .width(120.0)
                        .selected_text(format!("Saída {}", self.draft.sdi_device + 1))
                        .show_ui(ui, |ui| {
                            for d in 0..8u32 {
                                ui.selectable_value(
                                    &mut self.draft.sdi_device,
                                    d,
                                    format!("Saída {}", d + 1),
                                );
                            }
                        });
                });
                ui.vertical(|ui| {
                    field_label(ui, "Formato");
                    let label = |m: &str| {
                        SDI_MODES
                            .iter()
                            .find(|(n, _)| *n == m)
                            .map_or_else(|| m.to_owned(), |(_, l)| (*l).to_owned())
                    };
                    let current = if self.draft.sdi_mode == "auto" {
                        format!("Igual ao projeto ({})", label(auto))
                    } else {
                        label(&self.draft.sdi_mode)
                    };
                    ComboBox::from_id_salt("sdi-formato")
                        .width(200.0)
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.draft.sdi_mode,
                                "auto".to_owned(),
                                format!("Igual ao projeto ({})", label(auto)),
                            );
                            for (m, l) in SDI_MODES {
                                ui.selectable_value(&mut self.draft.sdi_mode, m.to_owned(), l);
                            }
                        });
                });
            });
            ui.add_space(2.0);
            ui.label(
                RichText::new(
                    "Placas com várias saídas (Duo, Quad) aparecem como Saída 1, 2, 3… O \
                     formato precisa ser um que o equipamento do outro lado aceite.",
                )
                .size(11.5)
                .color(color::text_faint()),
            );
            ui.add_space(8.0);
            Self::layers_row(ui, &mut self.draft.sdi_overlays);
            ui.add_space(8.0);
            if let Some((text, tone)) = running {
                kit::status_pill(ui, &text, tone, tone == color::program());
            } else {
                ui.label(
                    RichText::new("Precisa do Blackmagic Desktop Video (driver da placa).")
                        .size(11.5)
                        .color(color::text_faint()),
                );
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            let running = !app.snapshot.external.is_empty();
            ui.label(
                RichText::new(if running {
                    "A Externa está ligada: nome, placa e formato valem ao ligar de novo; as \
                     camadas valem na hora."
                } else {
                    "Salve e clique em Externa para ligar."
                })
                .size(12.0)
                .color(color::text_dim()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() {
                    let draft = self.draft.clone();
                    match app.engine.update_settings(|s| s.external = draft) {
                        Ok(()) => {
                            app.toasts.info("Saída Externa salva.");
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
