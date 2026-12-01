//! Barra inferior: Adicionar Entrada, Gravar, Transmitir (com menu de destinos)
//! e estatísticas.

use egui::{Align, CornerRadius, Layout, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sintonia_engine::EngineError;
use sintonia_engine::core::loudness::format_db;
use sintonia_engine::core::settings::StreamProtocol;
use sintonia_engine::core::state::{OutputInfo, OutputState};
use sintonia_engine::core::time::format_hms;

use crate::app::SintoniaApp;
use crate::dialogs::status_dot;
use crate::icons::Icon;
use crate::theme::{self, color};
use crate::widgets::{labeled_button, paint_fit_text};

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
        OutputState::Error(e) => info.note.clone().unwrap_or_else(|| format!("erro: {e}")),
    }
}

impl SintoniaApp {
    pub(crate) fn bottom_bar(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let stats_w = self.paint_stats(ui, full);
        // Os botões usam só o espaço à esquerda das estatísticas (nunca por cima delas).
        let left = full.with_max_x(full.max.x - stats_w - 16.0);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(left.expand2(vec2(0.0, 4.0)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 4.0;
        if labeled_button(
            ui,
            Some(Icon::Plus),
            "Adicionar Entrada",
            vec2(172.0, 32.0),
            None,
            true,
        )
        .on_hover_text(
            "Câmera, Blackmagic, NDI, microfone, arquivo ou gerador \
             (arquivos também podem ser arrastados para a janela)",
        )
        .clicked()
        {
            self.open_add_input();
        }
        ui.add_space(10.0);
        self.record_button(ui);
        ui.add_space(6.0);
        // Botões "em breve": aparecem só se houver espaço inteiro para eles.
        let fits = |ui: &Ui, w: f32| ui.available_width() >= w + 8.0;
        let stream_w = 166.0 + 58.0 + 34.0 + 10.0;
        if fits(ui, 84.0 + stream_w) {
            labeled_button(ui, None, "Externa", vec2(84.0, 32.0), None, false)
                .on_hover_text("Em breve: saída para placa de captura / NDI / câmera virtual");
            ui.add_space(6.0);
        }
        self.stream_button(ui);
        ui.add_space(6.0);
        for (label, tip) in [
            (
                "MultiCorder",
                "Em breve: gravação individual de cada entrada",
            ),
            ("PlayList", "Em breve: playlist automática de entradas"),
            ("Overlay", "Em breve: sobreposições (lower thirds, logos)"),
        ] {
            if fits(ui, 96.0) {
                labeled_button(ui, None, label, vec2(96.0, 32.0), None, false).on_hover_text(tip);
            }
        }
    }

    /// Estatísticas no canto direito; devolve a largura ocupada.
    fn paint_stats(&self, ui: &Ui, full: egui::Rect) -> f32 {
        let stats = self.snapshot.mixer.stats;
        let l = self.snapshot.mixer.loudness;
        let fps_color = if stats.fps + 1.0 < self.engine.format().fps() as f32 {
            color::warning()
        } else {
            color::text_dim()
        };
        let font = egui::FontId::proportional(11.0);
        let painter = ui.painter();
        let parts = [
            (format!("FPS {:.0}", stats.fps), fps_color),
            (
                format!("  ·  Render {:.1} ms", stats.render_time_ms),
                color::text_dim(),
            ),
            (
                format!("  ·  Perdidos {}", stats.dropped_frames),
                color::text_dim(),
            ),
            (
                format!("  ·  Master {} LUFS", format_db(l.integrated)),
                crate::dialogs::loudness_color(l.in_target()),
            ),
        ];
        let galleys: Vec<_> = parts
            .into_iter()
            .map(|(t, c)| (painter.layout_no_wrap(t, font.clone(), c), c))
            .collect();
        let total: f32 = galleys.iter().map(|(g, _)| g.size().x).sum();
        let mut x = full.max.x - total;
        for (g, c) in galleys {
            let y = full.center().y - g.size().y / 2.0;
            let w = g.size().x;
            painter.galley(pos2(x, y), g, c);
            x += w;
        }
        total
    }

    fn record_button(&mut self, ui: &mut Ui) {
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
    }

    /// Botão dividido: o lado esquerdo liga/desliga tudo; a seta abre os destinos.
    fn stream_button(&mut self, ui: &mut Ui) {
        let streams = self.snapshot.streams.clone();
        let running = streams
            .iter()
            .filter(|s| matches!(s.state, OutputState::Running { .. }))
            .count();
        let reconnecting = streams.iter().any(|s| s.note.is_some());
        let busy = streams
            .iter()
            .any(|s| s.state.is_active() || matches!(s.state, OutputState::Error(_)));
        let label = match streams.iter().find_map(|s| s.state.elapsed()) {
            Some(t) => format!("AO VIVO {}", format_hms(t)),
            None if reconnecting => "Reconectando…".to_owned(),
            None => "Transmitir".to_owned(),
        };
        let fill = if running > 0 {
            Some(color::program())
        } else if busy {
            Some(color::warning().gamma_multiply(0.85))
        } else {
            None
        };
        ui.spacing_mut().item_spacing.x = 0.0;
        let main = labeled_button(
            ui,
            Some(Icon::Broadcast),
            &label,
            vec2(166.0, 32.0),
            fill,
            true,
        )
        .on_hover_text("Liga/desliga todos os destinos habilitados");
        let caret = labeled_button(
            ui,
            Some(Icon::ChevronUp),
            &format!("{running}/{}", streams.len()),
            vec2(58.0, 32.0),
            fill.map(|c| c.gamma_multiply(0.85)),
            true,
        )
        .on_hover_text("Destinos de transmissão");
        ui.spacing_mut().item_spacing.x = 4.0;
        if main.clicked() {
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
        egui::Popup::menu(&caret)
            .align(egui::RectAlign::TOP_START)
            .width(420.0)
            .show(|ui| self.destinations_menu(ui));
        if labeled_button(ui, Some(Icon::Gear), "", vec2(30.0, 32.0), None, true)
            .on_hover_text("Configurações de transmissão")
            .clicked()
        {
            self.open_stream_dialog();
        }
    }

    fn destinations_menu(&mut self, ui: &mut Ui) {
        ui.set_width(420.0);
        // O estilo de menu deixa os botões sem moldura; aqui eles precisam parecer botões.
        ui.style_mut().visuals.widgets = ui.ctx().global_style().visuals.widgets.clone();
        ui.style_mut().spacing.button_padding = ui.ctx().global_style().spacing.button_padding;
        crate::menu::menu_header(ui, "Destinos de transmissão");
        let settings = self.engine.settings();
        let streams = self.snapshot.streams.clone();
        for (i, info) in streams.iter().enumerate() {
            let Some(dest) = settings.stream.destinations.get(i) else {
                continue;
            };
            let (dot, line) = crate::dialogs::stream_status_line(info);
            let name = if !dest.is_configured() {
                "não configurado".to_owned()
            } else {
                match (dest.service.default_url(), dest.protocol) {
                    (Some(_), _) => dest.service.label().to_owned(),
                    (None, StreamProtocol::Srt) => "SRT (servidor próprio)".to_owned(),
                    (None, StreamProtocol::Rtmp) => "RTMP (servidor próprio)".to_owned(),
                }
            };
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
            let painter = ui.painter_at(rect);
            if ui.rect_contains_pointer(rect) {
                painter.rect_filled(rect, CornerRadius::same(7), color::panel_2());
            }
            status_dot(ui, pos2(rect.min.x + 12.0, rect.center().y), dot);
            let text_w = rect.width() - 26.0 - 96.0;
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 26.0, rect.min.y + 14.0),
                egui::Align2::LEFT_CENTER,
                format!("{} · {name}", i + 1),
                theme::forte(13.5),
                if dest.enabled {
                    color::text()
                } else {
                    color::text_dim()
                },
                text_w,
            );
            let detail = match &info.state {
                OutputState::Idle if dest.is_configured() => {
                    format!("parado — {}", dest.display_url())
                }
                OutputState::Idle => "abra as configurações para cadastrar".to_owned(),
                _ => line,
            };
            paint_fit_text(
                &painter,
                pos2(rect.min.x + 26.0, rect.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                detail,
                egui::FontId::monospace(11.0),
                color::text_dim(),
                text_w,
            );
            let busy = info.state.is_active() || matches!(info.state, OutputState::Error(_));
            let btn_rect = egui::Rect::from_min_size(
                pos2(rect.max.x - 86.0, rect.center().y - 13.0),
                vec2(80.0, 26.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
            let (label, fill) = if busy {
                ("Parar", Some(color::program()))
            } else {
                ("Iniciar", None)
            };
            if labeled_button(
                &mut child,
                None,
                label,
                vec2(80.0, 26.0),
                fill,
                dest.is_configured(),
            )
            .clicked()
                && let Err(e) = self.engine.toggle_stream_destination(i)
            {
                self.toasts.error(format!("Destino {}: {e}", i + 1));
            }
            let _ = painter.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::NONE,
                StrokeKind::Inside,
            );
        }
        ui.separator();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 8.0) / 3.0;
            if ui
                .add(egui::Button::new("Iniciar todos").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                if let Err(e) = self.engine.start_streaming() {
                    self.toasts.error(format!("Transmissão: {e}"));
                }
            }
            if ui
                .add(egui::Button::new("Parar todos").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                self.engine.stop_streaming();
            }
            if ui
                .add(egui::Button::new("Configurações…").min_size(vec2(w, 28.0)))
                .clicked()
            {
                ui.close();
                self.open_stream_dialog();
            }
        });
    }
}
