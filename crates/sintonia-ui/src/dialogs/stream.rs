//! Janela Transmissão (5 destinos, no fluxo do vMix).

use egui::{ComboBox, CornerRadius, Grid, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::core::settings::{
    STREAM_QUALITY_PRESETS, StreamProtocol, StreamService, StreamSettings, thousands,
};
use sintonia_engine::core::state::{OutputInfo, OutputState};
use sintonia_engine::core::time::format_hms;
use sintonia_engine::core::vertical::StreamFormat;

use super::unsaved::CloseStep;
use super::{
    advanced_quality, encoder_combo, field_label, primary_button, quality_combo, secondary_button,
    status_dot,
};
use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::CenteredWindow;
use crate::widgets::{icon_button, labeled_button, paint_fit_text};

pub(crate) struct StreamDialog {
    draft: StreamSettings,
    start_with_stream: bool,
    selected: usize,
    show_key: bool,
    advanced: bool,
    /// Como estava ao abrir (para saber se há mudanças no X).
    saved: (StreamSettings, bool),
    /// Pergunta "Salvar as mudanças?" aberta.
    asking: bool,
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
            saved: (draft.clone(), start_with_stream),
            draft,
            start_with_stream,
            selected: 0,
            show_key: false,
            advanced: false,
            asking: false,
        }
    }

    fn changed(&self) -> bool {
        self.draft != self.saved.0 || self.start_with_stream != self.saved.1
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
        .centered(
            ctx,
            egui::Id::unique("janela-transmissao"),
            ctx.content_rect().center(),
        )
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([
            960.0,
            (ctx.content_rect().height() - 110.0).clamp(460.0, 640.0),
        ])
        .show(ctx, |ui| {
            egui::Panel::bottom("stream_footer")
                .show_separator_line(true)
                .frame(egui::Frame::new().inner_margin(super::FOOTER_MARGIN))
                .show(ui, |ui| self.footer(ui, app, &mut keep));
            egui::Panel::left("stream_destinations")
                .exact_size(270.0)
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
                .show(ui, |ui| {
                    self.form_header(ui, app);
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("transmissao-campos")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.form(ui, app));
                });
        });
        let changed = self.changed();
        match super::unsaved::close_step(ctx, "Transmissão", !open, changed, &mut self.asking) {
            CloseStep::Close => return false,
            CloseStep::Save if self.save(app) => {
                app.toasts.info("Configurações de transmissão salvas.");
                return false;
            }
            CloseStep::Save | CloseStep::Open => {}
        }
        keep
    }

    fn destinations(&mut self, ui: &mut Ui, app: &mut SintoniaApp) {
        super::section(ui, "DESTINOS");
        ui.add_space(2.0);
        for i in 0..self.draft.destinations.len() {
            let dest = &self.draft.destinations[i];
            let info = app.snapshot.streams.get(i).cloned().unwrap_or_default();
            let (dot, status) = status_line(&info);
            let selected = self.selected == i;
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
            let painter = ui.painter_at(rect.expand(1.0));
            let fill = if selected {
                color::panel_2()
            } else if response.hovered() {
                color::border()
            } else {
                color::panel()
            };
            painter.rect_filled(rect, CornerRadius::same(8), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(8),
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
            let top = rect.min.y + 16.0;
            let badge =
                egui::Rect::from_center_size(pos2(rect.min.x + 20.0, top), vec2(20.0, 20.0));
            painter.rect_filled(badge, CornerRadius::same(5), color::bg());
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                theme::forte(11.5),
                color::text(),
            );
            status_dot(ui, pos2(rect.max.x - 14.0, top), dot);
            let configured = dest.is_configured();
            // Formato só nos destinos já configurados (nos vazios só poluía).
            let name_right = if configured {
                crate::kit::paint_chip_right(
                    &painter,
                    pos2(rect.max.x - 26.0, top),
                    dest.format.tag(),
                    if dest.format.is_vertical() {
                        color::info()
                    } else {
                        color::text_faint()
                    },
                )
                .min
                .x
            } else {
                rect.max.x - 26.0
            };
            let name = if !dest.name.trim().is_empty() {
                dest.name.trim().to_owned()
            } else if configured {
                service_name(dest.service, dest.protocol).to_owned()
            } else {
                format!("Destino {}", i + 1)
            };
            paint_fit_text(
                &painter,
                pos2(badge.max.x + 8.0, top),
                egui::Align2::LEFT_CENTER,
                name,
                theme::forte(13.5),
                if configured && dest.enabled {
                    color::text()
                } else {
                    color::text_dim()
                },
                name_right - 8.0 - (badge.max.x + 8.0),
            );
            let detail = if !configured {
                "não configurado".to_owned()
            } else if !dest.enabled && matches!(info.state, OutputState::Idle) {
                "fora do botão Transmitir".to_owned()
            } else {
                status
            };
            paint_fit_text(
                &painter,
                pos2(badge.max.x + 8.0, rect.max.y - 13.0),
                egui::Align2::LEFT_CENTER,
                detail,
                egui::FontId::monospace(11.0),
                color::text_dim(),
                rect.max.x - 12.0 - (badge.max.x + 8.0),
            );
            if response.clicked() {
                self.selected = i;
            }
            ui.add_space(4.0);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = (ui.available_width() - 6.0) / 2.0;
            if labeled_button(
                ui,
                Some(Icon::Play),
                "Iniciar todos",
                vec2(w, 30.0),
                None,
                true,
            )
            .on_hover_text("Salva e põe no ar todos os destinos marcados para o Transmitir")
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
                vec2(w, 30.0),
                None,
                true,
            )
            .clicked()
            {
                app.engine.stop_streaming();
            }
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Cada destino tem sua própria qualidade. Se um cair, os outros continuam no ar.",
            )
            .size(11.5)
            .color(color::text_dim()),
        );
    }

    /// Topo do destino escolhido: nome, estado e o botão Iniciar/Parar (sempre visíveis).
    fn form_header(&mut self, ui: &mut Ui, app: &mut SintoniaApp) {
        let idx = self.selected;
        let info = app.snapshot.streams.get(idx).cloned().unwrap_or_default();
        let Some(dest) = self.draft.destinations.get_mut(idx) else {
            return;
        };
        let busy = info.state.is_active() || matches!(info.state, OutputState::Error(_));
        let mut start = false;
        let mut stop = false;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(dest.label(idx))
                    .font(theme::titulo(17.0))
                    .color(color::text()),
            );
            ui.add_space(6.0);
            let (text, tone, blink) = match &info.state {
                OutputState::Running { since } => (
                    format!("NO AR {}", format_hms(since.elapsed())),
                    color::program(),
                    false,
                ),
                OutputState::Starting => ("CONECTANDO".to_owned(), color::warning(), true),
                OutputState::Error(_) => ("COM PROBLEMA".to_owned(), color::warning(), true),
                OutputState::Stopping => ("FINALIZANDO".to_owned(), color::text_dim(), false),
                OutputState::Idle => ("PARADO".to_owned(), color::text_faint(), false),
            };
            crate::kit::status_pill(ui, &text, tone, blink);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy {
                    stop = labeled_button(
                        ui,
                        Some(Icon::Stop),
                        "Parar este destino",
                        vec2(170.0, 30.0),
                        Some(color::program()),
                        true,
                    )
                    .clicked();
                } else {
                    start = labeled_button(
                        ui,
                        Some(Icon::Play),
                        "Iniciar este destino",
                        vec2(170.0, 30.0),
                        None,
                        dest.is_configured(),
                    )
                    .on_disabled_hover_text("Preencha o servidor e a chave primeiro")
                    .clicked();
                }
            });
        });
        // Detalhes do envio (taxa, perdidos, fila, encoder) ou o problema.
        let (_, mut line) = status_line(&info);
        if let (OutputState::Running { .. }, Some(q)) = (&info.state, info.queue_seconds) {
            line.push_str(&crate::widgets::decimal_br(format!(" · fila {q:.1} s")));
        }
        if let Some(enc) = &info.encoder {
            line.push_str(&format!(" · {enc}"));
        }
        if busy {
            ui.add(
                egui::Label::new(
                    RichText::new(line)
                        .monospace()
                        .size(11.5)
                        .color(color::text_dim()),
                )
                .truncate(),
            );
        }
        ui.add_space(4.0);
        crate::widgets::checkbox(
            ui,
            &mut dest.enabled,
            "Entra no ar junto ao clicar em Transmitir",
        );
        if stop {
            app.engine.stop_stream_destination(idx);
        }
        if start
            && self.save(app)
            && let Err(e) = app.engine.start_stream_destination(idx)
        {
            app.toasts.error(format!("Destino {}: {e}", idx + 1));
        }
    }

    fn form(&mut self, ui: &mut Ui, app: &mut SintoniaApp) {
        let idx = self.selected;
        let project = app.engine.format();
        let vertical_format = app.engine.vertical_format();
        let vertical_on = app.snapshot.vertical.is_some();
        let choices = app.engine.diagnostics().video_encoder_choices.clone();
        let Some(dest) = self.draft.destinations.get_mut(idx) else {
            return;
        };
        let field_w = ui.available_width() - 160.0;
        let grid = |id: &str| {
            Grid::new(id)
                .num_columns(2)
                .spacing([14.0, 10.0])
                .min_col_width(146.0)
        };

        super::divider(ui);
        super::section(ui, "DESTINO");
        grid("stream_destino").show(ui, |ui| {
            field_label(ui, "Nome");
            ui.add(
                egui::TextEdit::singleline(&mut dest.name)
                    .desired_width(field_w)
                    .char_limit(40)
                    .hint_text(format!(
                        "ex.: YouTube do canal (vazio: Destino {})",
                        idx + 1
                    )),
            );
            ui.end_row();

            field_label(ui, "Serviço");
            ui.horizontal(|ui| {
                let before = dest.service;
                ComboBox::from_id_salt("service")
                    .width(field_w - 126.0)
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
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let w = (field_w - 4.0) / 2.0;
                    for (f, text, tip) in [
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
                        if labeled_button(
                            ui,
                            None,
                            text,
                            vec2(w, 30.0),
                            (dest.format == f).then(color::program),
                            true,
                        )
                        .on_hover_text(tip)
                        .clicked()
                        {
                            dest.format = f;
                        }
                    }
                });
                let note = match (dest.format.is_vertical(), vertical_on) {
                    (false, _) => "Para YouTube, Facebook e site (deitado).".to_owned(),
                    (true, true) => format!(
                        "Recebe a saída vertical ({}×{}) — modelo e fundo em Configurações → \
                         Saída vertical.",
                        vertical_format.width, vertical_format.height
                    ),
                    (true, false) => "A saída vertical liga sozinha quando este destino \
                                      entrar no ar."
                        .to_owned(),
                };
                ui.label(RichText::new(note).size(11.5).color(color::text_dim()));
            });
            ui.end_row();
        });

        super::divider(ui);
        super::section(ui, "CONEXÃO");
        grid("stream_conexao").show(ui, |ui| {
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
                        .desired_width(field_w - 64.0),
                );
                let eye_fill = self.show_key.then(color::border);
                if icon_button(ui, Icon::Eye, "Mostrar/ocultar a chave", eye_fill).clicked() {
                    self.show_key = !self.show_key;
                }
                if icon_button(ui, Icon::Paste, "Colar da área de transferência", None).clicked()
                {
                    ui.memory_mut(|m| m.request_focus(key_id));
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
            });
            ui.end_row();

            field_label(ui, "Se a conexão cair");
            crate::widgets::checkbox(ui, &mut dest.auto_reconnect, "Reconectar sozinho");
            ui.end_row();
        });

        super::divider(ui);
        super::section(ui, "QUALIDADE");
        grid("stream_qualidade").show(ui, |ui| {
            let format = if dest.format.is_vertical() {
                vertical_format
            } else {
                project
            };
            field_label(ui, "Predefinição");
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
            field_label(ui, "Encoder");
            encoder_combo(ui, "stream_encoder", &mut dest.encoder, &choices, field_w);
            ui.end_row();
        });
        // Fora da grade: o painel tem a altura dele (dentro, ficava por cima do Encoder).
        if self.advanced {
            ui.add_space(8.0);
            advanced_quality(ui, "stream_advanced", &mut dest.encoder);
        }
        ui.add_space(8.0);
    }

    fn footer(&mut self, ui: &mut Ui, app: &mut SintoniaApp, keep: &mut bool) {
        ui.horizontal(|ui| {
            crate::widgets::checkbox(
                ui,
                &mut self.start_with_stream,
                "Começar a gravar junto com a transmissão",
            )
            .on_hover_text("Vale para o botão Transmitir (todos os destinos)");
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
