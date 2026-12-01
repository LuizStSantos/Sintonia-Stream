//! Configurações de Transmissão (3 destinos, como no vMix).

use egui::{ComboBox, Grid, RichText, vec2};
use sintonia_engine::core::settings::{
    EncoderPreset, StreamProtocol, StreamService, StreamSettings,
};
use sintonia_engine::core::state::OutputState;

use crate::app::SintoniaApp;
use crate::theme::color;

pub(crate) struct StreamDialog {
    draft: StreamSettings,
    selected: usize,
    show_key: bool,
}

const AUDIO_BITRATES: [u32; 6] = [96, 128, 160, 192, 256, 320];

impl StreamDialog {
    pub(crate) fn new(draft: StreamSettings) -> Self {
        Self {
            draft,
            selected: 0,
            show_key: false,
        }
    }

    fn save(&self, app: &mut SintoniaApp) -> bool {
        let draft = self.draft.clone();
        match app.engine.update_settings(|s| s.stream = draft) {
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
        egui::Window::new("Configurações de Transmissão")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(540.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for i in 0..self.draft.destinations.len() {
                        let info = app.snapshot.streams.get(i);
                        let dot = match info.map(|i| &i.state) {
                            Some(OutputState::Running { .. }) => " • no ar",
                            Some(OutputState::Error(_)) => " • erro",
                            _ => "",
                        };
                        let enabled = self.draft.destinations[i].enabled;
                        let label = format!(
                            "Destino {}{}{}",
                            i + 1,
                            if enabled { "" } else { " (off)" },
                            dot
                        );
                        if ui.selectable_label(self.selected == i, label).clicked() {
                            self.selected = i;
                        }
                    }
                });
                ui.separator();

                let idx = self.selected;
                let Some(dest) = self.draft.destinations.get_mut(idx) else {
                    return;
                };
                Grid::new("stream_dest")
                    .num_columns(2)
                    .spacing([14.0, 8.0])
                    .show(ui, |ui| {
                        ui.label("Habilitado");
                        ui.checkbox(
                            &mut dest.enabled,
                            "Transmitir para este destino ao clicar em Transmitir",
                        );
                        ui.end_row();

                        ui.label("Serviço");
                        let before = dest.service;
                        ComboBox::from_id_salt("service")
                            .width(260.0)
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
                        ui.end_row();

                        ui.label("Protocolo");
                        ComboBox::from_id_salt("protocol")
                            .width(120.0)
                            .selected_text(dest.protocol.label())
                            .show_ui(ui, |ui| {
                                for p in StreamProtocol::ALL {
                                    ui.selectable_value(&mut dest.protocol, p, p.label());
                                }
                            });
                        ui.end_row();

                        ui.label("URL");
                        let hint = match dest.protocol {
                            StreamProtocol::Rtmp => "rtmp://servidor/app",
                            StreamProtocol::Srt => "srt://servidor:9000?latency=200",
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut dest.url)
                                .hint_text(hint)
                                .desired_width(360.0),
                        );
                        ui.end_row();

                        ui.label(match dest.protocol {
                            StreamProtocol::Rtmp => "Chave",
                            StreamProtocol::Srt => "Stream ID",
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut dest.stream_key)
                                    .password(!self.show_key)
                                    .hint_text("chave de transmissão")
                                    .desired_width(320.0),
                            );
                            let active = self.show_key.then(color::panel_2);
                            if crate::widgets::icon_button(
                                ui,
                                crate::icons::Icon::Eye,
                                "Mostrar/ocultar a chave",
                                active,
                            )
                            .clicked()
                            {
                                self.show_key = !self.show_key;
                            }
                        });
                        ui.end_row();
                    });

                ui.add_space(6.0);
                egui::CollapsingHeader::new("Qualidade")
                    .default_open(true)
                    .show(ui, |ui| {
                        let enc = &mut dest.encoder;
                        Grid::new("stream_quality")
                            .num_columns(2)
                            .spacing([14.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Bitrate de vídeo");
                                ui.add(
                                    egui::DragValue::new(&mut enc.video_bitrate_kbps)
                                        .range(300..=50_000)
                                        .speed(50)
                                        .suffix(" kbps"),
                                );
                                ui.end_row();

                                ui.label("Bitrate de áudio");
                                ComboBox::from_id_salt("abitrate")
                                    .selected_text(format!("{} kbps", enc.audio_bitrate_kbps))
                                    .show_ui(ui, |ui| {
                                        for b in AUDIO_BITRATES {
                                            ui.selectable_value(
                                                &mut enc.audio_bitrate_kbps,
                                                b,
                                                format!("{b} kbps"),
                                            );
                                        }
                                    });
                                ui.end_row();

                                ui.label("Intervalo de keyframe");
                                ui.add(
                                    egui::DragValue::new(&mut enc.keyframe_interval_s)
                                        .range(1..=10)
                                        .suffix(" s"),
                                );
                                ui.end_row();

                                ui.label("Preset (x264)");
                                ComboBox::from_id_salt("preset")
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
                        let encoders = app.engine.diagnostics().video_encoders.join(", ");
                        ui.label(
                            RichText::new(format!("Encoders encontrados: {encoders}"))
                                .small()
                                .color(color::text_dim()),
                        );
                    });

                ui.add_space(6.0);
                if let Some(info) = app.snapshot.streams.get(idx) {
                    let (text, c) = match &info.state {
                        OutputState::Idle => ("Parado".to_owned(), color::text_dim()),
                        OutputState::Starting => ("Conectando…".to_owned(), color::accent()),
                        OutputState::Running { since } => (
                            format!(
                                "No ar há {} ({})",
                                sintonia_engine::core::time::format_hms(since.elapsed()),
                                info.encoder.clone().unwrap_or_default()
                            ),
                            color::program(),
                        ),
                        OutputState::Stopping => ("Finalizando…".to_owned(), color::text_dim()),
                        OutputState::Error(e) => (format!("Erro: {e}"), color::warning()),
                    };
                    ui.label(RichText::new(format!("Status: {text}")).color(c));
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let active = app.snapshot.streams.get(idx).is_some_and(|s| {
                        s.state.is_active() || matches!(s.state, OutputState::Error(_))
                    });
                    if active {
                        if crate::widgets::labeled_button(
                            ui,
                            Some(crate::icons::Icon::Stop),
                            "Parar este destino",
                            vec2(170.0, 28.0),
                            Some(color::program()),
                            true,
                        )
                        .clicked()
                        {
                            app.engine.stop_stream_destination(idx);
                        }
                    } else if crate::widgets::labeled_button(
                        ui,
                        Some(crate::icons::Icon::Play),
                        "Iniciar este destino",
                        vec2(170.0, 28.0),
                        None,
                        true,
                    )
                    .clicked()
                        && self.save(app)
                        && let Err(e) = app.engine.start_stream_destination(idx)
                    {
                        app.toasts.error(format!("Destino {}: {e}", idx + 1));
                    }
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
                            && self.save(app)
                        {
                            app.toasts.info("Configurações de transmissão salvas.");
                            keep = false;
                        }
                    });
                });
            });
        open && keep
    }
}
