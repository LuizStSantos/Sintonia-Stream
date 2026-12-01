//! Barra inferior: Adicionar Entrada, Gravar, Transmitir e estatísticas.

use egui::{Align, Layout, RichText, Ui, vec2};
use sintonia_engine::EngineError;
use sintonia_engine::core::state::{OutputInfo, OutputState};
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::color;
use crate::widgets::labeled_button;

fn output_fill(info: &OutputInfo) -> Option<egui::Color32> {
    match info.state {
        OutputState::Running { .. } | OutputState::Starting => Some(color::program()),
        OutputState::Stopping => Some(color::program().gamma_multiply(0.5)),
        OutputState::Error(_) => Some(color::warning().gamma_multiply(0.85)),
        OutputState::Idle => None,
    }
}

fn state_text(info: &OutputInfo) -> String {
    match &info.state {
        OutputState::Idle => "parado".to_owned(),
        OutputState::Starting => "conectando…".to_owned(),
        OutputState::Running { since } => format!("no ar {}", format_hms(since.elapsed())),
        OutputState::Stopping => "finalizando…".to_owned(),
        OutputState::Error(e) => format!("erro: {e}"),
    }
}

impl SintoniaApp {
    pub(crate) fn bottom_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if labeled_button(
                ui,
                Some(Icon::Plus),
                "Adicionar Entrada",
                vec2(172.0, 32.0),
                None,
                true,
            )
            .on_hover_text("Adicionar vídeo, imagem ou áudio (ou arraste arquivos para a janela)")
            .clicked()
            {
                self.pick_files();
            }
            ui.add_space(10.0);

            // ---- Gravar
            let rec = self.snapshot.recording.clone();
            let rec_label = match rec.state.elapsed() {
                Some(t) => format!("REC {}", format_hms(t)),
                None => "Gravar".to_owned(),
            };
            let tip = format!("Gravação: {}\n{}", state_text(&rec), rec.detail);
            if labeled_button(
                ui,
                Some(Icon::Record),
                &rec_label,
                vec2(134.0, 32.0),
                output_fill(&rec),
                true,
            )
            .on_hover_text(tip)
            .clicked()
                && let Err(e) = self.engine.toggle_recording()
            {
                self.toasts.error(format!("Gravação: {e}"));
            }
            if labeled_button(ui, Some(Icon::Gear), "", vec2(30.0, 32.0), None, true)
                .on_hover_text("Configurações de gravação")
                .clicked()
            {
                self.open_recording_dialog();
            }
            ui.add_space(6.0);

            // ---- Externa (futuro)
            labeled_button(ui, None, "Externa", vec2(84.0, 32.0), None, false)
                .on_hover_text("Em breve: saída para placa de captura / NDI / câmera virtual");
            ui.add_space(6.0);

            // ---- Transmitir
            let streams = self.snapshot.streams.clone();
            let live = streams
                .iter()
                .find(|s| s.state.is_active() || matches!(s.state, OutputState::Error(_)));
            let stream_label = match streams.iter().find_map(|s| s.state.elapsed()) {
                Some(t) => format!("AO VIVO {}", format_hms(t)),
                None => "Transmitir".to_owned(),
            };
            let fill = live.and_then(output_fill);
            let tip = streams
                .iter()
                .enumerate()
                .map(|(i, s)| format!("Destino {}: {} ({})", i + 1, state_text(s), s.detail))
                .collect::<Vec<_>>()
                .join("\n");
            if labeled_button(
                ui,
                Some(Icon::Broadcast),
                &stream_label,
                vec2(172.0, 32.0),
                fill,
                true,
            )
            .on_hover_text(tip)
            .clicked()
            {
                match self.engine.toggle_streaming() {
                    Ok(()) => {}
                    Err(EngineError::NoStreamDestination) => {
                        self.toasts
                            .error("Configure um destino de transmissão antes de entrar no ar.");
                        self.open_stream_dialog();
                    }
                    Err(e) => self.toasts.error(format!("Transmissão: {e}")),
                }
            }
            if labeled_button(ui, Some(Icon::Gear), "", vec2(30.0, 32.0), None, true)
                .on_hover_text("Configurações de transmissão")
                .clicked()
            {
                self.open_stream_dialog();
            }
            ui.add_space(6.0);

            for (label, tip) in [
                (
                    "MultiCorder",
                    "Em breve: gravação individual de cada entrada",
                ),
                ("PlayList", "Em breve: playlist automática de entradas"),
                ("Overlay", "Em breve: sobreposições (lower thirds, logos)"),
            ] {
                labeled_button(ui, None, label, vec2(96.0, 32.0), None, false).on_hover_text(tip);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let stats = self.snapshot.mixer.stats;
                let fps_color = if stats.fps + 1.0 < self.engine.format().fps() as f32 {
                    color::warning()
                } else {
                    color::text_dim()
                };
                ui.label(
                    RichText::new(format!("Perdidos: {}", stats.dropped_frames))
                        .small()
                        .color(color::text_dim()),
                );
                ui.label(
                    RichText::new(format!("Render: {:.1} ms", stats.render_time_ms))
                        .small()
                        .color(color::text_dim()),
                );
                ui.label(
                    RichText::new(format!("FPS: {:.0}", stats.fps))
                        .small()
                        .color(fps_color),
                );
            });
        });
    }
}
