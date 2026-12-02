//! Janela Transmissão (5 destinos, no fluxo do vMix).

use egui::{ComboBox, CornerRadius, Grid, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::settings::{
    STREAM_QUALITY_PRESETS, StreamProtocol, StreamService, StreamSettings, thousands,
};
use sintonia_engine::core::state::{OutputInfo, OutputState};
use sintonia_engine::core::time::format_hms;
use sintonia_engine::core::vertical::StreamFormat;

use super::{
    advanced_quality, encoder_combo, field_label, primary_button, quality_combo, secondary_button,
    status_dot, status_frame,
};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{icon_button, labeled_button, paint_fit_text};

pub(crate) struct StreamDialog {
    draft: StreamSettings,
    start_with_stream: bool,
    selected: usize,
    show_key: bool,
    advanced: bool,
}

/// Rótulo do serviço de um destino.
fn service_name(service: StreamService, protocol: StreamProtocol) -> &'static str {
    match (service, protocol) {
        (StreamService::Custom, StreamProtocol::Srt) => "Personalizado (SRT)",
        (StreamService::Custom, StreamProtocol::Rtmp) => "Personalizado (RTMP)",
        (s, _) => s.label(),
    }
}

/// Texto curto de status de um destino.
pub(crate) fn status_line(info: &OutputInfo) -> (egui::Color32, String) {
    match &info.state {
        OutputState::Running { since } => {
            let mut parts = vec![format!("no ar {}", format_hms(since.elapsed()))];
            if let Some(k) = info.bitrate_kbps {
                parts.push(format!("{} kbps", thousands(k)));
            }
            parts.push(format!("{} perdidos", info.dropped_frames));
            (color::program(), parts.join(" · "))
        }
        OutputState::Starting => (color::warning(), "conectando…".to_owned()),
        OutputState::Stopping => (color::text_dim(), "finalizando…".to_owned()),
        OutputState::Error(e) => (
            color::warning(),
            info.note.clone().unwrap_or_else(|| format!("erro: {e}")),
        ),
        OutputState::Idle => (color::text_faint(), "parado".to_owned()),
    }
}

impl StreamDialog {
    pub(crate) fn new(draft: StreamSettings, start_with_stream: bool) -> Self {
        Self {
            draft,
            start_with_stream,
            selected: 0,
            show_key: false,
            advanced: false,
        }
    }

    fn save(&self, app: &mut SintoniaApp) -> bool {
        let draft = self.draft.clone();
        let with_rec = self.start_with_stream;
        match app.engine.update_settings(|s| {
            s.stream = draft;
            s.recording.start_with_stream = with_rec;
        }) {
            Ok(()) => true,
            Err(e) => {
                app.toasts.error(format!("Falha ao salvar: {e}"));
                false
            }
        }
    }

    /// Desenha a janela. Retorna `false` quando deve fechar.
    pub(crate) fn show(&mut self, ctx: &egui::Context, app: &mut SintoniaApp) -> bool {
        let mut open = true;
        let mut keep = true;
        egui::Window::new(
            RichText::new("Transmissão")
                .font(theme::titulo(16.0))
                .color(color::text()),
        )
        .id(egui::Id::unique("janela-transmissao"))
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([920.0, 560.0])
        .show(ctx, |ui| {
            egui::Panel::bottom("stream_footer")
                .show_separator_line(true)
                .frame(egui::Frame::new().inner_margin(super::FOOTER_MARGIN))
                .show(ui, |ui| self.footer(ui, app, &mut keep));
            egui::Panel::left("stream_destinations")
                .exact_size(260.0)
                .resizable(false)
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    left: 0,
                    right: 16,
                    top: 4,
                    bottom: 10,
                }))
                .show(ui, |ui| self.destinations(ui, app));
            egui::CentralPanel::default()
                .frame(egui::Frame::new().inner_margin(super::CONTENT_MARGIN))
                .show(ui, |ui| self.form(ui, app));
        });
        open && keep
    }

    fn destinations(&mut self, ui: &mut Ui, app: &SintoniaApp) {
        super::section(ui, "DESTINOS");
        ui.add_space(4.0);
        for i in 0..self.draft.destinations.len() {
            let dest = &self.draft.destinations[i];
            let info = app.snapshot.streams.get(i).cloned().unwrap_or_default();
            let (dot, status) = status_line(&info);
            let selected = self.selected == i;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
            let painter = ui.painter_at(rect.expand(1.0));
            let fill = if selected {
                color::panel_2()
            } else if response.hovered() {
                color::border()
            } else {
                color::panel()
            };
            painter.rect_filled(rect, CornerRadius::same(9), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(9),
                Stroke::new(
                    if selected { 1.5 } else { 1.0 },
                    if selected {
                        color::program()
                    } else {
                        color::border()
                    },
                ),
                StrokeKind::Inside,
            );
            let badge = egui::Rect::from_min_size(rect.min + vec2(10.0, 8.0), vec2(22.0, 22.0));
            painter.rect_filled(badge, CornerRadius::same(6), color::bg());
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                theme::forte(12.0),
                color::text(),
            );
            // Nome dado pelo operador e, depois, o serviço.
            let service = if dest.is_configured() {
                service_name(dest.service, dest.protocol)
            } else {
                "não configurado"
            };
            let name = if dest.name.trim().is_empty() {
                service.to_owned()
            } else {
                format!("{} · {service}", dest.name.trim())
            };
            let mut name_right = rect.max.x - 26.0;
            if !dest.enabled {
                let off = painter.text(
                    pos2(rect.max.x - 26.0, badge.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "desligado",
                    egui::FontId::proportional(11.0),
                    color::text_faint(),
                );
                name_right = off.min.x - 8.0;
            }
            if dest.format.is_vertical() {
                let tag = crate::kit::paint_chip_right(
                    &painter,
                    pos2(name_right, badge.center().y),
                    dest.format.tag(),
                    color::info(),
                );
                name_right = tag.min.x - 6.0;
            }
            paint_fit_text(
                &painter,
                pos2(badge.max.x + 8.0, badge.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                theme::forte(13.5),
                color::text(),
                name_right - (badge.max.x + 8.0),
            );
            status_dot(ui, pos2(rect.max.x - 14.0, badge.center().y), dot);
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 12.0, rect.max.y - 12.0),
                egui::Align2::LEFT_CENTER,
                status,
                egui::FontId::monospace(11.0),
                color::text_dim(),
                rect.width() - 24.0,
            );
            if response.clicked() {
                self.selected = i;
            }
            ui.add_space(5.0);
        }
        // No fluxo (logo abaixo dos cartões): nunca por cima do último destino.
        ui.add_space(6.0);
        ui.label(
            RichText::new(
                "Cada destino tem sua própria qualidade. Se um cair, os outros continuam no ar.",
            )
            .small()
            .color(color::text_dim()),
        );
    }

    fn form(&mut self, ui: &mut Ui, app: &mut SintoniaApp) {
        let idx = self.selected;
        let project = app.engine.format();
        let vertical_format = app.engine.vertical_format();
        let vertical_on = app.snapshot.vertical.is_some();
        let choices = app.engine.diagnostics().video_encoder_choices.clone();
        let info = app.snapshot.streams.get(idx).cloned().unwrap_or_default();
        let Some(dest) = self.draft.destinations.get_mut(idx) else {
            return;
        };
        let field_w = ui.available_width() - 150.0;

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(dest.label(idx))
                    .font(theme::titulo(16.0))
                    .color(color::text()),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                crate::widgets::checkbox(ui, &mut dest.enabled, "Incluir ao clicar em Transmitir");
            });
        });
        ui.add_space(8.0);

        Grid::new("stream_form")
            .num_columns(2)
            .spacing([14.0, 10.0])
            .min_col_width(130.0)
            .show(ui, |ui| {
                field_label(ui, "Nome");
                ui.add(
                    egui::TextEdit::singleline(&mut dest.name)
                        .desired_width(field_w)
                        .char_limit(40)
                        .hint_text(format!(
                            "ex.: YouTube da igreja (vazio: Destino {})",
                            idx + 1
                        )),
                );
                ui.end_row();

                field_label(ui, "Serviço");
                ui.horizontal(|ui| {
                    let before = dest.service;
                    ComboBox::from_id_salt("service")
                        .width(field_w - 130.0)
                        .selected_text(dest.service.label())
                        .show_ui(ui, |ui| {
                            for s in StreamService::ALL {
                                ui.selectable_value(&mut dest.service, s, s.label());
                            }
                        });
                    if dest.service != before
                        && let Some(url) = dest.service.default_url()
                    {
                        dest.url = url.to_owned();
                        dest.protocol = StreamProtocol::Rtmp;
                    }
                    ComboBox::from_id_salt("protocol")
                        .width(110.0)
                        .selected_text(dest.protocol.label())
                        .show_ui(ui, |ui| {
                            for p in StreamProtocol::ALL {
                                ui.selectable_value(&mut dest.protocol, p, p.label());
                            }
                        });
                });
                ui.end_row();

                field_label(ui, "Formato");
                ui.vertical(|ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let w = (field_w - 6.0) / 2.0;
                        for (f, title, hint) in [
                            (
                                StreamFormat::Horizontal,
                                "Horizontal 16:9",
                                "YouTube, Facebook, site",
                            ),
                            (
                                StreamFormat::Vertical,
                                "Vertical 9:16",
                                "Instagram, TikTok, YouTube Shorts, Kwai",
                            ),
                        ] {
                            if super::choice_card(
                                ui,
                                vec2(w, 50.0),
                                title,
                                None,
                                hint,
                                dest.format == f,
                                color::program(),
                            )
                            .clicked()
                            {
                                dest.format = f;
                            }
                        }
                    });
                    if dest.format.is_vertical() {
                        let note = if vertical_on {
                            format!(
                                "Recebe a saída vertical ({}×{}). Modelo e fundo em \
                                 Configurações → Saída vertical.",
                                vertical_format.width, vertical_format.height
                            )
                        } else {
                            "A saída vertical liga sozinha quando este destino entrar no ar \
                             (modelo e fundo em Configurações → Saída vertical)."
                                .to_owned()
                        };
                        ui.label(RichText::new(note).size(12.0).color(color::text_dim()));
                    }
                });
                ui.end_row();

                field_label(ui, "Servidor (URL)");
                let hint = match dest.protocol {
                    StreamProtocol::Rtmp => "rtmp://servidor/app",
                    StreamProtocol::Srt => "srt://servidor:9000?latency=200",
                };
                ui.add(
                    egui::TextEdit::singleline(&mut dest.url)
                        .hint_text(hint)
                        .font(egui::FontId::monospace(12.5))
                        .desired_width(field_w),
                );
                ui.end_row();

                field_label(
                    ui,
                    match dest.protocol {
                        StreamProtocol::Rtmp => "Chave da transmissão",
                        StreamProtocol::Srt => "Stream ID",
                    },
                );
                ui.horizontal(|ui| {
                    let key_id = ui.make_persistent_id("stream_key");
                    ui.add(
                        egui::TextEdit::singleline(&mut dest.stream_key)
                            .id(key_id)
                            .password(!self.show_key)
                            .hint_text("cole aqui a chave do serviço")
                            .font(egui::FontId::monospace(12.5))
                            .desired_width(field_w - 70.0),
                    );
                    let eye_fill = self.show_key.then(color::border);
                    if icon_button(ui, Icon::Eye, "Mostrar/ocultar a chave", eye_fill).clicked() {
                        self.show_key = !self.show_key;
                    }
                    if icon_button(ui, Icon::Paste, "Colar da área de transferência", None)
                        .clicked()
                    {
                        ui.memory_mut(|m| m.request_focus(key_id));
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                });
                ui.end_row();

                field_label(ui, "Qualidade");
                let format = if dest.format.is_vertical() {
                    vertical_format
                } else {
                    project
                };
                if quality_combo(
                    ui,
                    "stream_quality",
                    &mut dest.encoder,
                    &STREAM_QUALITY_PRESETS,
                    &format,
                    field_w,
                ) {
                    self.advanced = !self.advanced;
                }
                ui.end_row();
                if self.advanced {
                    ui.label("");
                    advanced_quality(ui, "stream_advanced", &mut dest.encoder);
                    ui.end_row();
                }

                field_label(ui, "Encoder");
                encoder_combo(ui, "stream_encoder", &mut dest.encoder, &choices, field_w);
                ui.end_row();

                field_label(ui, "Opções");
                ui.vertical(|ui| {
                    crate::widgets::checkbox(
                        ui,
                        &mut dest.auto_reconnect,
                        "Reconectar automaticamente se a conexão cair",
                    );
                    crate::widgets::checkbox(
                        ui,
                        &mut self.start_with_stream,
                        "Começar a gravar junto com a transmissão",
                    );
                });
                ui.end_row();
            });

        ui.add_space(16.0);
        {
            status_frame(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot, line) = status_line(&info);
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    status_dot(ui, r.center(), dot);
                    ui.vertical(|ui| {
                        let title = match info.state {
                            OutputState::Running { .. } => "No ar",
                            OutputState::Starting => "Conectando",
                            OutputState::Error(_) => "Com problema",
                            OutputState::Stopping => "Finalizando",
                            OutputState::Idle => "Parado",
                        };
                        ui.label(RichText::new(title).font(theme::forte(13.5)));
                        let mut extra = line;
                        if let (OutputState::Running { .. }, Some(q)) =
                            (&info.state, info.queue_seconds)
                        {
                            extra.push_str(&format!(" · fila {q:.1} s"));
                        }
                        if let Some(enc) = &info.encoder {
                            extra.push_str(&format!(" · {enc}"));
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(extra)
                                    .monospace()
                                    .size(11.0)
                                    .color(color::text_dim()),
                            )
                            .truncate(),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let busy =
                            info.state.is_active() || matches!(info.state, OutputState::Error(_));
                        if busy {
                            if labeled_button(
                                ui,
                                Some(Icon::Stop),
                                &format!("Parar destino {}", idx + 1),
                                vec2(170.0, 30.0),
                                Some(color::program()),
                                true,
                            )
                            .clicked()
                            {
                                app.engine.stop_stream_destination(idx);
                            }
                        } else if labeled_button(
                            ui,
                            Some(Icon::Play),
                            &format!("Iniciar destino {}", idx + 1),
                            vec2(170.0, 30.0),
                            None,
                            true,
                        )
                        .clicked()
                            && self.save(app)
                            && let Err(e) = app.engine.start_stream_destination(idx)
                        {
                            app.toasts.error(format!("Destino {}: {e}", idx + 1));
                        }
                    });
                });
            });
        }
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            if labeled_button(
                ui,
                Some(Icon::Play),
                "Iniciar todos",
                vec2(140.0, 30.0),
                None,
                true,
            )
            .clicked()
                && self.save(app)
                && let Err(e) = app.engine.start_streaming()
            {
                app.toasts.error(format!("Transmissão: {e}"));
            }
            if labeled_button(
                ui,
                Some(Icon::Stop),
                "Parar todos",
                vec2(130.0, 30.0),
                None,
                true,
            )
            .clicked()
            {
                app.engine.stop_streaming();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Salvar").clicked() && self.save(app) {
                    app.toasts.info("Configurações de transmissão salvas.");
                    *keep = false;
                }
                if secondary_button(ui, "Cancelar").clicked() {
                    *keep = false;
                }
            });
        });
    }
}
