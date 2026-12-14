//! Área de produção: monitor de Preview, painel de transições e monitor de Output.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, Sense, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use sintonia_engine::core::automation::timezone_label;
use sintonia_engine::core::center_column::{CenterColumn, ColumnClock, MAX_CLOCKS};
use sintonia_engine::core::state::PlaybackState;
use sintonia_engine::core::{InputId, TransitionKind};

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::color;
use crate::widgets::{
    fit_aspect, icon_button, paint_frame, paint_vertical_meter, switcher_button, tally_header,
    tally_header_with_room, tbar, timeline_bar,
};

const CENTER_WIDTH: f32 = 168.0;
/// Cabeçalho do monitor (rótulo + faixa de tally de 3 px com folga para o texto).
const HEADER_H: f32 = 30.0;
/// Barra embaixo do Preview/Output: tempo grande em cima, linha do tempo embaixo.
const MEDIA_BAR_H: f32 = 54.0;
const METER_W: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Monitor {
    Preview,
    Output,
}

const GAP: f32 = 6.0;
/// Altura mínima reservada para a lista de entradas.
const MIN_INPUTS_H: f32 = 210.0;
/// T-bar mais baixa que ainda dá para arrastar com calma.
const MIN_TBAR_H: f32 = 36.0;
/// Curso da T-bar que a coluna guarda antes de mostrar uma transição a mais
/// (abaixo disso, a Transição 4, 3, 2, 1 sai da coluna).
const TBAR_ROOM: f32 = 64.0;
/// O menor painel de produção na divisória (monitores ainda legíveis).
const MIN_PRODUCTION_H: f32 = HEADER_H + 120.0 + MEDIA_BAR_H + 12.0;
/// Folga de cada lado do vídeo no monitor vertical.
const VERTICAL_PAD: f32 = 8.0;

/// Tamanhos da área de produção.
struct Sizes {
    /// Espaço de cada lado da coluna de transições (o monitor fica no meio dele).
    slot_w: f32,
    column_w: f32,
    video_w: f32,
    video_h: f32,
    /// Largura da coluna do monitor vertical (quando aparece).
    vertical_w: Option<f32>,
}

impl SintoniaApp {
    /// O monitor vertical aparece ao lado do Output.
    fn show_vertical_monitor(&self) -> bool {
        self.snapshot.vertical.as_ref().is_some_and(|v| v.monitor)
    }

    /// Tamanho do vídeo dos monitores para uma área disponível.
    fn monitor_video_size(&self, avail: egui::Vec2) -> Sizes {
        let fmt = self.engine.format();
        let aspect = fmt.width as f32 / fmt.height.max(1) as f32;
        let max_h = (avail.y - HEADER_H - MEDIA_BAR_H - 12.0).max(80.0);
        if !self.show_vertical_monitor() {
            let column_w = ((avail.x - CENTER_WIDTH - GAP * 2.0) / 2.0).max(240.0);
            // Ambos os monitores têm o mesmo tamanho (reservando espaço para o medidor).
            let mut video_w = column_w - METER_W - 4.0;
            let mut video_h = video_w / aspect;
            if video_h > max_h {
                video_h = max_h;
                video_w = video_h * aspect;
            }
            // Limitado pela altura (divisória, tela baixa): o monitor encolhe e
            // fica no meio do seu lado, como no vMix (`production_area`).
            let slot_w = column_w;
            let column_w = column_w.min((video_w + METER_W + 4.0).max(240.0));
            return Sizes {
                slot_w,
                column_w,
                video_w,
                video_h,
                vertical_w: None,
            };
        }
        // Com o monitor vertical: a coluna dele tem a largura de um vídeo 9:16
        // da mesma altura; Preview e Output ficam um pouco menores para caber.
        let v = self.engine.vertical_format();
        let v_aspect = v.width as f32 / v.height.max(1) as f32;
        let fixed = CENTER_WIDTH + GAP * 3.0 + 2.0 * (METER_W + 4.0) + VERTICAL_PAD * 2.0;
        let mut video_w = ((avail.x - fixed) / (2.0 + v_aspect / aspect)).max(200.0);
        let mut video_h = video_w / aspect;
        if video_h > max_h {
            video_h = max_h;
            video_w = video_h * aspect;
        }
        let vertical_w = video_h * v_aspect + VERTICAL_PAD * 2.0;
        let column_w =
            ((avail.x - CENTER_WIDTH - GAP * 3.0 - vertical_w) / 2.0).max(video_w + METER_W + 4.0);
        Sizes {
            slot_w: column_w,
            column_w,
            video_w,
            video_h,
            vertical_w: Some(vertical_w),
        }
    }

    /// Altura do painel de produção dada a área total disponível: a escolhida
    /// na divisória (entre o mínimo e a automática) ou a automática.
    pub(crate) fn production_height(&self, avail: egui::Vec2) -> f32 {
        let auto = self.auto_production_height(avail);
        match self.production_share {
            Some(share) => (avail.y * share).clamp(MIN_PRODUCTION_H.min(auto), auto),
            None => auto,
        }
    }

    /// Monitores do maior tamanho que cabe, deixando espaço para as entradas.
    /// Tela em pé (monitor vertical): como no vMix, o painel fica da altura dos
    /// monitores e a coluna de transições se aperta para caber nela.
    fn auto_production_height(&self, avail: egui::Vec2) -> f32 {
        let usable = egui::vec2(avail.x - 12.0, (avail.y - MIN_INPUTS_H).max(200.0));
        let video_h = self.monitor_video_size(usable).video_h;
        HEADER_H + video_h + MEDIA_BAR_H + 12.0
    }

    /// Divisória entre o Preview/Output e as entradas (como no vMix): arrastar
    /// diminui os monitores e abre espaço para as entradas; arrastar até o
    /// fim ou dar duplo clique volta ao tamanho automático.
    pub(crate) fn production_splitter(&mut self, ui: &mut Ui, production: Rect, area: egui::Vec2) {
        let y = production.bottom();
        let rect = Rect::from_x_y_ranges(production.x_range(), (y - 4.0)..=(y + 4.0));
        let response = ui
            .interact(
                rect,
                egui::Id::unique("divisoria-producao"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let auto = self.auto_production_height(area);
            let h = pointer.y - production.top();
            self.production_share =
                (h < auto - 2.0).then(|| (h / area.y.max(1.0)).clamp(0.05, 1.0));
            self.splitter_dragging = true;
        }
        if response.drag_stopped() {
            self.splitter_dragging = false;
        }
        if response.double_clicked() {
            self.production_share = None;
        }
        // Puxador discreto no meio; a linha acende ao passar o mouse.
        let active = response.hovered() || response.dragged();
        let painter = ui.painter();
        if active {
            painter.hline(
                production.x_range().shrink(6.0),
                y,
                Stroke::new(2.0, color::accent()),
            );
        }
        let grip = Rect::from_center_size(pos2(production.center().x, y), vec2(44.0, 4.0));
        painter.rect_filled(
            grip,
            2.0,
            if active {
                color::accent()
            } else {
                color::text_faint()
            },
        );
    }

    pub(crate) fn production_area(&mut self, ui: &mut Ui) {
        let avail = ui.available_size();
        let gap = GAP;
        let Sizes {
            slot_w,
            column_w,
            video_w,
            video_h,
            vertical_w,
        } = self.monitor_video_size(avail);

        // Monitores menores que o seu lado (divisória, tela baixa): como no
        // vMix, a coluna de transições fica parada no meio e cada monitor fica
        // no meio do seu lado (não colado na coluna).
        let pad = ((slot_w - column_w) / 2.0).max(0.0);
        let used = slot_w * 2.0 + CENTER_WIDTH + gap * 2.0 + vertical_w.map_or(0.0, |w| w + gap);
        let lead = ((avail.x - used) / 2.0).max(0.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if lead + pad > 0.5 {
                ui.add_space(lead + pad);
            }
            ui.allocate_ui(vec2(column_w, avail.y), |ui| {
                ui.set_min_width(column_w);
                self.monitor(ui, Monitor::Preview, column_w, video_w, video_h);
            });
            if pad > 0.5 {
                ui.add_space(pad);
            }
            ui.allocate_ui_with_layout(
                vec2(CENTER_WIDTH, avail.y),
                Layout::top_down(Align::Min),
                |ui| self.transition_panel(ui, HEADER_H + video_h + MEDIA_BAR_H),
            );
            if pad > 0.5 {
                ui.add_space(pad);
            }
            ui.allocate_ui(vec2(column_w, avail.y), |ui| {
                ui.set_min_width(column_w);
                self.monitor(ui, Monitor::Output, column_w, video_w, video_h);
            });
            if let Some(w) = vertical_w {
                ui.allocate_ui(vec2(w, avail.y), |ui| {
                    self.vertical_monitor(ui, w, video_h);
                });
            }
        });
    }

    /// Monitor "Vertical 9:16": o que vai para os destinos 9:16 e a gravação vertical.
    fn vertical_monitor(&mut self, ui: &mut Ui, width: f32, video_h: f32) {
        let Some(status) = self.snapshot.vertical.clone() else {
            return;
        };
        let busy = status.streaming > 0 || status.recording;
        let tally = if busy {
            color::program()
        } else {
            color::text_faint()
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (header, _) = ui.allocate_exact_size(vec2(width, HEADER_H), Sense::hover());
            tally_header(ui, header, "Vertical 9:16", "", tally);
            let gear = Rect::from_center_size(
                pos2(header.max.x - 18.0, header.center().y - 1.5),
                vec2(26.0, 22.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(gear));
            if icon_button(
                &mut child,
                Icon::Gear,
                "Configurações da saída vertical",
                None,
            )
            .clicked()
            {
                self.open_vertical_window();
            }

            let (area, response) = ui.allocate_exact_size(vec2(width, video_h), Sense::click());
            ui.painter()
                .rect_filled(area, CornerRadius::ZERO, color::panel());
            let video = area.shrink2(vec2(VERTICAL_PAD, 0.0));
            if let Some(img) = paint_frame(ui, video, self.textures.vertical())
                && self.safe_areas.vertical_guide
                && self.safe_areas.social_zones
            {
                crate::safe_areas::paint_social_zones(&ui.painter_at(img), img);
            }
            ui.painter().rect_stroke(
                video,
                CornerRadius::ZERO,
                Stroke::new(1.0, color::border()),
                StrokeKind::Outside,
            );
            let mut badges: Vec<(Icon, &str)> = Vec::new();
            if status.streaming > 0 {
                badges.push((Icon::Broadcast, "AO VIVO"));
            }
            if status.recording {
                badges.push((Icon::Record, "REC"));
            }
            let painter = ui.painter_at(video);
            let mut y = video.min.y + 6.0;
            for (icon, text) in badges {
                let galley = painter.layout_no_wrap(
                    text.to_owned(),
                    crate::theme::forte(11.0),
                    color::on_color(),
                );
                let r = Rect::from_min_size(
                    pos2(video.min.x + 6.0, y),
                    galley.size() + vec2(24.0, 4.0),
                );
                painter.rect_filled(r, CornerRadius::same(4), color::program());
                icon.paint(
                    &painter,
                    Rect::from_min_size(
                        r.min + vec2(4.0, 2.0),
                        egui::Vec2::splat(r.height() - 4.0),
                    ),
                    color::on_color(),
                );
                painter.galley(r.min + vec2(19.0, 2.0), galley, color::on_color());
                y = r.max.y + 4.0;
            }
            let tip = if status.streaming > 0 {
                format!(
                    "{} · no ar em {} destino(s) 9:16 — duplo clique: configurações",
                    status.summary, status.streaming
                )
            } else {
                format!("{} — duplo clique: configurações", status.summary)
            };
            if response.on_hover_text(tip).double_clicked() {
                self.open_vertical_window();
            }

            let (foot, _) = ui.allocate_exact_size(vec2(width, MEDIA_BAR_H), Sense::hover());
            let painter = ui.painter_at(foot);
            painter.rect_filled(foot, CornerRadius::ZERO, color::panel());
            Icon::Portrait.paint(
                &painter,
                Rect::from_center_size(pos2(foot.min.x + 14.0, foot.center().y), vec2(13.0, 13.0)),
                color::text_dim(),
            );
            crate::widgets::paint_fit_text(
                &painter,
                pos2(foot.min.x + 26.0, foot.center().y),
                egui::Align2::LEFT_CENTER,
                status.summary.clone(),
                egui::FontId::proportional(11.5),
                color::text_dim(),
                foot.width() - 34.0,
            );
        });
    }

    fn monitor(&mut self, ui: &mut Ui, which: Monitor, column_w: f32, video_w: f32, video_h: f32) {
        let mixer = &self.snapshot.mixer;
        let (input, label, tally) = match which {
            Monitor::Preview => (mixer.preview, "Preview", color::preview()),
            Monitor::Output => (mixer.program, "Output", color::program()),
        };
        let name = self.input_label(input);
        let frame_w = video_w + METER_W + 4.0;
        // Centraliza horizontalmente dentro da coluna.
        let pad = ((column_w - frame_w) / 2.0).max(0.0);

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.horizontal(|ui| {
                ui.add_space(pad);
                let (header, _) = ui.allocate_exact_size(vec2(frame_w, HEADER_H), Sense::hover());
                if which == Monitor::Preview {
                    // Botão das áreas seguras no canto do título (como no vMix).
                    tally_header_with_room(
                        ui,
                        header,
                        label,
                        &name,
                        tally,
                        crate::safe_areas::HEADER_BUTTON_ROOM,
                    );
                    self.safe_area_button(ui, header);
                } else {
                    tally_header(ui, header, label, &name, tally);
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(pad);
                ui.spacing_mut().item_spacing.x = 4.0;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(video_w, video_h), Sense::click());
                let texture = match which {
                    Monitor::Preview => self.textures.preview(),
                    Monitor::Output => self.textures.program(),
                };
                let img = paint_frame(ui, rect, texture).unwrap_or_else(|| {
                    let f = self.engine.format();
                    fit_aspect(rect, f.width as f32 / f.height.max(1) as f32)
                });
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, color::border()),
                    StrokeKind::Outside,
                );
                self.paint_safe_areas(ui, img, which == Monitor::Output);
                self.monitor_overlays(ui, which, rect);
                if which == Monitor::Preview && response.double_clicked() {
                    self.engine.quick_play();
                }

                let (meter_rect, _) =
                    ui.allocate_exact_size(vec2(METER_W, video_h), Sense::hover());
                let levels = match which {
                    Monitor::Output => self.snapshot.mixer.master_levels,
                    Monitor::Preview => input
                        .and_then(|id| self.snapshot.inputs.iter().find(|i| i.id == id))
                        .map(|i| i.levels)
                        .unwrap_or_default(),
                };
                paint_vertical_meter(ui, meter_rect, levels);
            });
            ui.horizontal(|ui| {
                ui.add_space(pad);
                self.media_bar(ui, input, frame_w);
            });
        });
    }

    /// Botão das áreas seguras no cabeçalho do Preview, com o menu.
    fn safe_area_button(&mut self, ui: &mut Ui, header: Rect) {
        let tip = crate::safe_areas::button_tip(&self.safe_areas);
        let mut child = ui.new_child(
            egui::UiBuilder::new().max_rect(crate::safe_areas::header_button_rect(header)),
        );
        let resp = icon_button(
            &mut child,
            Icon::SafeArea,
            &tip,
            self.safe_areas.any().then(color::selected),
        );
        egui::Popup::menu(&resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.safe_area_menu(ui));
    }

    fn monitor_overlays(&self, ui: &Ui, which: Monitor, rect: Rect) {
        let painter = ui.painter_at(rect);
        let mut badges: Vec<(Option<Icon>, String, Color32)> = Vec::new();
        if which == Monitor::Output {
            if self.snapshot.streams.iter().any(|s| s.state.is_active()) {
                badges.push((Some(Icon::Broadcast), "AO VIVO".into(), color::program()));
            }
            if self.snapshot.recording.state.is_active() {
                badges.push((Some(Icon::Record), "REC".into(), color::program()));
            }
            if self.snapshot.mixer.ftb_active {
                badges.push((None, "FTB".into(), Color32::from_rgb(0x55, 0x55, 0x5c)));
            }
        }
        if let Some(tr) = self.snapshot.mixer.transition
            && which == Monitor::Output
        {
            badges.push((
                None,
                format!("{} {:>3.0}%", tr.kind.label(), tr.progress * 100.0),
                color::accent(),
            ));
        }
        let mut x = rect.min.x + 8.0;
        for (icon, text, fill) in badges {
            let galley = painter.layout_no_wrap(text, crate::theme::forte(12.0), color::on_color());
            let icon_w = if icon.is_some() { 19.0 } else { 0.0 };
            let r = Rect::from_min_size(
                egui::pos2(x, rect.min.y + 8.0),
                galley.size() + vec2(10.0 + icon_w, 4.0),
            );
            painter.rect_filled(r, CornerRadius::same(4), fill);
            if let Some(icon) = icon {
                let ir = Rect::from_min_size(
                    r.min + vec2(4.0, 2.0),
                    egui::Vec2::splat(r.height() - 4.0),
                );
                icon.paint(&painter, ir, color::on_color());
            }
            painter.galley(r.min + vec2(5.0 + icon_w, 2.0), galley, color::on_color());
            x = r.max.x + 6.0;
        }
    }

    /// Controles de reprodução da entrada mostrada no monitor.
    fn media_bar(&mut self, ui: &mut Ui, input: Option<InputId>, width: f32) {
        let info = input.and_then(|id| self.snapshot.inputs.iter().find(|i| i.id == id).cloned());
        let (rect, _) = ui.allocate_exact_size(vec2(width, MEDIA_BAR_H), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, color::panel());
        let painter = ui.painter_at(rect);
        let Some(info) = info else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Nenhuma entrada",
                egui::FontId::proportional(12.0),
                color::text_dim(),
            );
            return;
        };
        if !info.kind.has_timeline() {
            // Imagem e fontes ao vivo: sem play/pause nem linha do tempo.
            let text = match (&info.device, &info.state) {
                (_, PlaybackState::Error(e)) if info.kind.is_live() => {
                    format!("{} — {e} · reconectando…", info.title)
                }
                (Some(device), _) => format!("Ao vivo — {device}"),
                (None, _) if info.kind.is_live() => format!("Ao vivo — {}", info.title),
                (None, _) => format!("{} — {}", info.kind.label(), info.title),
            };
            crate::icons::kind_icon(info.kind).paint(
                &painter,
                Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), vec2(16.0, 16.0)),
                color::text_dim(),
            );
            crate::widgets::paint_fit_text(
                &painter,
                pos2(rect.min.x + 30.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                text,
                egui::FontId::proportional(12.0),
                color::text_dim(),
                rect.width() - 40.0,
            );
            return;
        }

        // Linha de cima: decorrido / total / restante do trecho (Mark In → Mark
        // Out); o restante fica âmbar nos últimos 10 s.
        let total = info.play_length();
        let remaining = info.remaining();
        let fmt = |d: Option<std::time::Duration>| {
            d.map_or_else(
                || "--:--:--".to_owned(),
                sintonia_engine::core::time::format_hms,
            )
        };
        let ending = remaining.is_some_and(|r| r <= std::time::Duration::from_secs(10))
            && info.state == PlaybackState::Playing;
        let texts = [fmt(info.elapsed()), fmt(total), fmt(remaining)];
        let line = |size: f32, sep: &str| {
            let font = egui::FontId::monospace(size);
            let tones = [
                color::text(),
                color::text_dim(),
                if ending {
                    color::warning()
                } else {
                    color::text()
                },
            ];
            let mut job = egui::text::LayoutJob::default();
            for (i, (text, tone)) in texts.iter().zip(tones).enumerate() {
                if i > 0 {
                    job.append(
                        sep,
                        0.0,
                        egui::TextFormat::simple(font.clone(), color::text_faint()),
                    );
                }
                job.append(text, 0.0, egui::TextFormat::simple(font.clone(), tone));
            }
            job
        };
        // Monitor estreito (tela em pé): separadores curtos e letra menor, sem
        // cortar os tempos.
        let room = rect.width() - 10.0;
        let mut galley = painter.layout_job(line(15.0, "  /  "));
        if galley.size().x > room {
            galley = painter.layout_job(line(15.0, " / "));
        }
        if galley.size().x > room {
            let size = (15.0 * room / galley.size().x).floor().max(9.0);
            galley = painter.layout_job(line(size, " / "));
        }
        let top = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 26.0));
        painter.galley(
            pos2(
                top.center().x - galley.size().x / 2.0,
                top.center().y - galley.size().y / 2.0 + 1.0,
            ),
            galley,
            color::text(),
        );

        // Linha de baixo: loop · linha do tempo · Restart · Play/Pausa.
        let bottom = Rect::from_min_max(
            pos2(rect.min.x + 4.0, rect.min.y + 27.0),
            rect.max - vec2(4.0, 3.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bottom)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(bottom);
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 4.0;
        let loop_fill = info.looping.then_some(color::accent().gamma_multiply(0.8));
        if icon_button(ui, Icon::Loop, "Repetir (loop)", loop_fill).clicked() {
            let _ = self.engine.set_looping(info.id, !info.looping);
        }
        let buttons_w = 64.0 + 26.0 + 8.0;
        let bar_w = (ui.available_width() - buttons_w).max(40.0);
        if let Some(to) = timeline_bar(
            ui,
            ("linha-do-tempo", info.id.raw()),
            info.position,
            info.duration,
            (info.mark_in, info.mark_out),
            vec2(bar_w, 22.0),
        ) {
            let _ = self.engine.seek(info.id, to);
        }
        if crate::widgets::labeled_button(ui, None, "Restart", vec2(64.0, 22.0), None, true)
            .on_hover_text("Voltar ao início")
            .clicked()
        {
            let _ = self.engine.restart(info.id);
        }
        let playing = info.state == PlaybackState::Playing;
        let (icon, tip) = if playing {
            (Icon::Pause, "Pausar")
        } else {
            (Icon::Play, "Tocar")
        };
        if icon_button(
            ui,
            icon,
            tip,
            playing.then_some(color::preview().gamma_multiply(0.7)),
        )
        .clicked()
        {
            let _ = self.engine.toggle_play(info.id);
        }
    }

    /// Coluna central: Quick Play, Cut, 4 transições, T-bar e FTB.
    /// Coluna central no modelo do vMix: Quick Play e Cut grandes, os 4 botões de
    /// transição com a seta ▾ (efeito e duração), FTB e a T-bar embaixo.
    fn transition_panel(&mut self, ui: &mut Ui, height: f32) {
        Frame::new()
            .fill(color::panel())
            .stroke(Stroke::new(1.0, color::border()))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(CENTER_WIDTH - 18.0);
                let inner_h = height - 18.0;
                ui.set_min_height(inner_h);
                ui.set_max_height(inner_h);
                // Coluna mais baixa que os botões (divisória, monitor em pé): rola
                // em vez de cortar.
                egui::ScrollArea::vertical()
                    .id_salt("coluna-transicoes")
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.transition_column(ui, height, inner_h));
            });
    }

    /// Conteúdo da coluna de transições; `inner_h` é a altura visível (a T-bar
    /// fica com o que sobrar, nunca menos que `MIN_TBAR_H`).
    fn transition_column(&mut self, ui: &mut Ui, height: f32, inner_h: f32) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let top = ui.cursor().top();
        let left = |ui: &Ui| inner_h - (ui.cursor().top() - top);
        let w = ui.available_width();
        let transition = self.snapshot.mixer.transition;
        let auto_running = transition.is_some_and(|t| !t.manual);

        // O que aparece é escolhido em Configurações → Coluna central; o
        // escondido continua nos atalhos de teclado e na API.
        let settings = self.engine.settings();
        let column = &settings.interface.center_column;
        let mut shown_rows: Vec<usize> = (0..settings.transitions.len())
            .filter(|slot| column.transitions.get(*slot).copied().unwrap_or(true))
            .collect();
        // Telas baixas (ex.: 1280×720): botões mais baixos para sobrar curso na
        // T-bar. Monitores baixos (divisória lá em cima, tela em pé): em vez de
        // esmagar, a coluna vai escondendo as transições de baixo para cima
        // (4, 3, 2, 1 — seguem nos atalhos e na API). Nem assim cabe: como no
        // vMix, Quick Play e Cut lado a lado, FTB junto dos overlays e T-bar
        // sem a linha de status.
        let compact = height < 400.0;
        let sizes = if compact {
            (32.0, 28.0, 26.0, 28.0, 4.0)
        } else {
            (40.0, 36.0, 34.0, 36.0, 6.0)
        };
        let need = |rows: usize| column_need(column, rows, sizes);
        while !shown_rows.is_empty() && inner_h < need(shown_rows.len()) {
            shown_rows.pop();
        }
        let tight = compact && inner_h < need(0);
        let (qp_h, cut_h, row_h, ftb_h, gap) = if tight {
            (28.0, 28.0, 24.0, 24.0, 3.0)
        } else {
            sizes
        };

        if tight && column.quick_play && column.cut {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let bw = (w - 4.0) / 2.0;
                self.quick_play_button(ui, vec2(bw, qp_h), auto_running);
                self.cut_button(ui, vec2(bw, cut_h));
            });
            ui.add_space(gap + 2.0);
        } else {
            if column.quick_play {
                self.quick_play_button(ui, vec2(w, qp_h), auto_running);
                ui.add_space(gap);
            }
            if column.cut {
                self.cut_button(ui, vec2(w, cut_h));
                ui.add_space(gap + if tight { 2.0 } else { 4.0 });
            }
        }
        for &slot in &shown_rows {
            if let Some(cfg) = settings.transitions.get(slot) {
                self.transition_row(ui, slot, *cfg, w, row_h, transition);
                ui.add_space(gap);
            }
        }
        if !shown_rows.is_empty() {
            ui.add_space(if tight { 2.0 } else { 4.0 });
        }
        // Overlays 1–4 (como no vMix): acesos = no ar. Clique tira do ar;
        // livre, põe a entrada do Preview na camada.
        if tight && column.ftb && column.overlays {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                self.ftb_button(ui, vec2(44.0, ftb_h));
                self.overlay_buttons(ui, w - 48.0, ftb_h, false);
            });
            ui.add_space(gap + 2.0);
        } else {
            if column.ftb {
                self.ftb_button(ui, vec2(w, ftb_h));
                ui.add_space(gap + 2.0);
            }
            if column.overlays {
                self.overlay_buttons(ui, w, row_h - 2.0, !tight);
                ui.add_space(gap + 2.0);
            }
        }

        // Relógios, cada um no seu fuso.
        // Sem altura para eles e uma T-bar com curso, ficam numa linha só.
        // Coluna apertada: os relógios saem antes da T-bar encolher.
        let shown = column.clocks.len().min(MAX_CLOCKS) as f32;
        // Coluna apertada: sem a linha de status embaixo da T-bar.
        let status_h = if tight { 0.0 } else { 16.0 };
        let tbar_min = if column.tbar {
            MIN_TBAR_H + status_h + gap
        } else {
            0.0
        };
        if !column.clocks.is_empty() && left(ui) - tbar_min - gap - 2.0 >= shown * 27.0 {
            let tbar_room = if column.tbar {
                90.0 + status_h + gap
            } else {
                0.0
            };
            let room = left(ui) - tbar_room - gap - 2.0;
            clocks(ui, w, &column.clocks, compact, room);
            ui.add_space(gap + 2.0);
        }
        if !column.tbar {
            return;
        }

        // T-bar com toda a altura que sobrou, como no vMix.
        let tbar_h = (left(ui) - status_h - gap).max(MIN_TBAR_H);
        let mut value = self.tbar;
        let response = ui
            .horizontal(|ui| {
                ui.add_space((w - 60.0) / 2.0);
                tbar(ui, &mut value, vec2(60.0, tbar_h))
            })
            .inner;
        if response.dragged() || response.clicked() {
            self.tbar = value;
            self.engine.set_tbar(value.min(0.995));
        }
        if response.drag_stopped() && self.tbar >= 0.95 {
            self.engine.set_tbar(1.0);
            self.tbar = 0.0;
        }
        if !response.dragged() && !transition.is_some_and(|t| t.manual) {
            self.tbar = 0.0;
        }
        if tight {
            return;
        }
        ui.add_space(gap);
        let status = match transition {
            Some(t) => format!(
                "{} {}: {:.0}%",
                if t.manual { "T-bar" } else { "Transição" },
                t.kind.label(),
                t.progress * 100.0
            ),
            None => "Pronto".to_owned(),
        };
        crate::widgets::fixed_text(
            ui,
            vec2(w, status_h),
            status,
            egui::FontId::proportional(11.0),
            color::text_dim(),
            egui::Align2::CENTER_CENTER,
        );
    }

    fn quick_play_button(&mut self, ui: &mut Ui, size: egui::Vec2, auto_running: bool) {
        let active = auto_running.then_some(color::accent());
        if switcher_button(ui, "Quick Play", size, active)
            .on_hover_text("Transição do Preview para o Output (Espaço)")
            .clicked()
        {
            self.engine.quick_play();
        }
    }

    fn cut_button(&mut self, ui: &mut Ui, size: egui::Vec2) {
        if switcher_button(ui, "Cut", size, None)
            .on_hover_text("Corte seco do Preview para o Output (Enter)")
            .clicked()
        {
            self.engine.cut();
        }
    }

    fn ftb_button(&mut self, ui: &mut Ui, size: egui::Vec2) {
        let mixer = &self.snapshot.mixer;
        let fill = if mixer.ftb_active {
            let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
            Some(if blink || mixer.ftb_level < 1.0 {
                color::program()
            } else {
                color::program().gamma_multiply(0.6)
            })
        } else {
            None
        };
        if switcher_button(ui, "FTB", size, fill)
            .on_hover_text("Fade To Black: escurece o Output e o áudio (F)")
            .clicked()
        {
            self.engine.toggle_fade_to_black();
        }
    }

    /// Fileira "OVERLAY 1 2 3 4" da coluna de transições (`label` = com o
    /// rótulo OVERLAY em cima; sem ele na coluna apertada).
    fn overlay_buttons(&mut self, ui: &mut Ui, width: f32, height: f32, label: bool) {
        let preview = self.snapshot.mixer.preview;
        let preview_name = preview.map(|id| self.input_label(Some(id)));
        let layers = self.snapshot.mixer.overlays;
        if label {
            crate::widgets::fixed_text(
                ui,
                vec2(width, 14.0),
                "OVERLAY".to_owned(),
                egui::FontId::proportional(10.5),
                color::text_dim(),
                egui::Align2::LEFT_CENTER,
            );
            ui.add_space(3.0);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let bw = (width - 12.0) / 4.0;
            for (i, layer) in layers.iter().enumerate() {
                let busy = layer.is_busy();
                let name = layer.input.map(|id| self.input_label(Some(id)));
                // Travada: apagada; no ar, acesa meio fosca. Sem clique.
                let fill = match (busy, layer.locked) {
                    (true, true) => Some(color::program().gamma_multiply(0.4)),
                    (true, false) => Some(color::program()),
                    (false, _) => None,
                };
                let tip = match (&name, &preview_name) {
                    (Some(n), _) if layer.locked => format!(
                        "Camada {} travada: {n} no ar — só a automação ou a PlayList tira \
                         (destrave em Configurações → Camadas de overlay)",
                        i + 1
                    ),
                    _ if layer.locked => format!(
                        "Camada {} travada: só a automação põe ou tira \
                         (destrave em Configurações → Camadas de overlay)",
                        i + 1
                    ),
                    (Some(n), _) => format!("Camada {}: {n} no ar — clique para tirar", i + 1),
                    (None, Some(p)) => {
                        format!("Camada {} livre — clique para pôr {p} (Preview)", i + 1)
                    }
                    (None, None) => format!("Camada {} livre", i + 1),
                };
                let enabled = !layer.locked && (busy || preview.is_some());
                if crate::widgets::labeled_button(
                    ui,
                    None,
                    &(i + 1).to_string(),
                    vec2(bw, height),
                    fill,
                    enabled,
                )
                .on_hover_text(tip)
                .clicked()
                {
                    let result = if busy {
                        self.engine.overlay_out(i)
                    } else if let Some(id) = preview {
                        self.engine.overlay_toggle_input(i, id)
                    } else {
                        Ok(())
                    };
                    if let Err(e) = result {
                        self.toasts.error(format!("Overlay: {e}"));
                    }
                }
            }
        });
    }

    /// Botão de transição dividido: o corpo executa; a seta abre efeito e duração.
    fn transition_row(
        &mut self,
        ui: &mut Ui,
        slot: usize,
        cfg: sintonia_engine::core::TransitionConfig,
        width: f32,
        height: f32,
        running: Option<sintonia_engine::core::state::TransitionStatus>,
    ) {
        const CARET_W: f32 = 24.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let main_rect = Rect::from_min_max(rect.min, pos2(rect.max.x - CARET_W, rect.max.y));
        let caret_rect = Rect::from_min_max(pos2(rect.max.x - CARET_W, rect.min.y), rect.max);
        let main = ui.interact(
            main_rect,
            ui.scope_id().with(("trans", slot)),
            Sense::click(),
        );
        let caret = ui.interact(
            caret_rect,
            ui.scope_id().with(("trans-menu", slot)),
            Sense::click(),
        );
        let active = running
            .filter(|t| !t.manual && t.kind == cfg.kind)
            .is_some();
        let painter = ui.painter_at(rect.expand(1.0));
        let r_main = CornerRadius {
            nw: 5,
            sw: 5,
            ne: 0,
            se: 0,
        };
        let r_caret = CornerRadius {
            nw: 0,
            sw: 0,
            ne: 5,
            se: 5,
        };
        let fill = |hovered: bool| {
            if active {
                color::accent()
            } else if hovered {
                color::button_hover()
            } else {
                color::button()
            }
        };
        painter.rect_filled(main_rect, r_main, fill(main.hovered()));
        painter.rect_filled(caret_rect, r_caret, fill(caret.hovered()));
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, color::border()),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                pos2(caret_rect.min.x, rect.min.y + 1.0),
                pos2(caret_rect.min.x, rect.max.y - 1.0),
            ],
            Stroke::new(1.0, color::border()),
        );
        let fg = if active {
            color::on_color()
        } else {
            color::text()
        };
        let dim = if active {
            color::on_color()
        } else {
            color::text_dim()
        };
        let cy = rect.center().y;
        painter.text(
            pos2(main_rect.min.x + 8.0, cy),
            egui::Align2::LEFT_CENTER,
            (slot + 1).to_string(),
            egui::FontId::monospace(10.5),
            dim,
        );
        let dur = format_duration_ms(cfg.duration_ms);
        let dur_g = painter.layout_no_wrap(dur, egui::FontId::monospace(10.5), dim);
        let dur_w = dur_g.size().x;
        painter.galley(
            pos2(main_rect.max.x - 6.0 - dur_w, cy - dur_g.size().y / 2.0),
            dur_g,
            dim,
        );
        crate::widgets::paint_fit_text(
            &painter,
            pos2(main_rect.min.x + 22.0, cy),
            egui::Align2::LEFT_CENTER,
            cfg.kind.label(),
            crate::theme::forte(13.0),
            fg,
            main_rect.width() - 22.0 - dur_w - 12.0,
        );
        Icon::ChevronDown.paint(
            &painter,
            caret_rect.shrink2(vec2(5.0, (height - 14.0) / 2.0)),
            fg,
        );
        if main
            .on_hover_text(format!(
                "Transição {}: {} em {} (clique para executar)",
                slot + 1,
                cfg.kind.label(),
                format_duration_ms(cfg.duration_ms)
            ))
            .clicked()
        {
            self.engine.transition_slot(slot);
        }
        let caret = caret.on_hover_text("Escolher efeito e duração");
        egui::Popup::menu(&caret)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                crate::menu::menu_spacing(ui);
                crate::menu::menu_header(ui, &format!("Transição {}", slot + 1));
                for kind in TransitionKind::ALL {
                    if crate::menu::MenuItem::new(kind.label())
                        .selected(kind == cfg.kind)
                        .show(ui)
                        .clicked()
                    {
                        ui.close();
                        self.update_transition(slot, kind, cfg.duration_ms);
                    }
                }
                ui.separator();
                crate::menu::menu_header(ui, "Duração");
                // Os botões daqui precisam de moldura (o estilo de menu tira).
                ui.style_mut().visuals.widgets = ui.ctx().global_style().visuals.widgets.clone();
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let step = 100;
                    if ui
                        .add(egui::Button::new("−").min_size(vec2(30.0, 26.0)))
                        .clicked()
                    {
                        self.update_transition(
                            slot,
                            cfg.kind,
                            cfg.duration_ms.saturating_sub(step),
                        );
                    }
                    crate::widgets::fixed_text(
                        ui,
                        vec2(104.0, 26.0),
                        format!("{} ms", cfg.duration_ms),
                        egui::FontId::monospace(13.0),
                        color::text(),
                        egui::Align2::CENTER_CENTER,
                    );
                    if ui
                        .add(egui::Button::new("+").min_size(vec2(30.0, 26.0)))
                        .clicked()
                    {
                        self.update_transition(
                            slot,
                            cfg.kind,
                            (cfg.duration_ms + step).min(10_000),
                        );
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    for ms in [250u32, 500, 1000, 2000] {
                        if ui
                            .add(
                                egui::Button::new(format_duration_ms(ms))
                                    .min_size(vec2(42.0, 24.0)),
                            )
                            .clicked()
                        {
                            self.update_transition(slot, cfg.kind, ms);
                        }
                    }
                });
                ui.add_space(4.0);
            });
    }

    fn update_transition(&mut self, slot: usize, kind: TransitionKind, duration_ms: u32) {
        let result = self.engine.update_settings(|s| {
            if let Some(t) = s.transitions.get_mut(slot) {
                t.kind = kind;
                t.duration_ms = duration_ms;
            }
        });
        if let Err(e) = result {
            self.toasts
                .error(format!("Falha ao salvar configurações: {e}"));
        }
    }
}

/// "250 ms", "0,5 s", "1 s", "1,5 s" (vírgula decimal, como no Brasil).
fn format_duration_ms(ms: u32) -> String {
    if ms < 1000 && !ms.is_multiple_of(500) {
        return format!("{ms} ms");
    }
    let secs = ms as f32 / 1000.0;
    if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{secs:.1} s").replace('.', ",")
    }
}

/// Altura que a coluna central pede com `rows` linhas de transição e a T-bar
/// com `TBAR_ROOM` de curso; `sizes` = (Quick Play, Cut, linha, FTB, espaço),
/// como desenhados em `transition_column` (relógios só entram se sobrar).
fn column_need(
    column: &CenterColumn,
    rows: usize,
    (qp, cut, row, ftb, gap): (f32, f32, f32, f32, f32),
) -> f32 {
    let on = |shown: bool| f32::from(u8::from(shown));
    let transitions = if rows == 0 {
        0.0
    } else {
        rows as f32 * (row + gap) + 4.0
    };
    on(column.quick_play) * (qp + gap)
        + on(column.cut) * (cut + gap + 4.0)
        + transitions
        + on(column.ftb) * (ftb + gap + 2.0)
        + on(column.overlays) * (14.0 + 3.0 + row - 2.0 + gap + 2.0)
        + on(column.tbar) * (TBAR_ROOM + gap + 16.0)
}

/// Relógios da coluna central: a hora grande e o nome (ou o fuso) embaixo.
/// Se não couberem assim em `room` (altura), ficam numa linha só: hora à
/// esquerda e nome à direita.
fn clocks(ui: &mut Ui, width: f32, clocks: &[ColumnClock], compact: bool, room: f32) {
    let now = chrono::Utc::now();
    let shown = &clocks[..clocks.len().min(MAX_CLOCKS)];
    let (time_size, label_h) = if compact { (17.0, 12.0) } else { (21.0, 13.0) };
    // Caixa: margens de 2 px em cima e embaixo, borda de 1 px; 3 px entre caixas.
    let tall = time_size + 4.0 + label_h + 6.0 + 3.0;
    let one_line = shown.len() as f32 * tall > room;
    let inner = width - 10.0;
    for (i, clock) in shown.iter().enumerate() {
        if i > 0 {
            ui.add_space(3.0);
        }
        let text = clock.time_text(now);
        let tz = clock.timezone.trim();
        let tip = if tz.is_empty() {
            "Horário do computador".to_owned()
        } else {
            format!("Fuso: {} ({tz})", timezone_label(tz))
        };
        Frame::new()
            .fill(color::bg())
            .stroke(Stroke::new(1.0, color::border()))
            .corner_radius(4.0)
            .inner_margin(Margin::symmetric(4, 2))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if one_line {
                    let (rect, _) = ui.allocate_exact_size(vec2(inner, 18.0), Sense::hover());
                    let painter = ui.painter_at(rect);
                    let time = painter.text(
                        rect.left_center(),
                        egui::Align2::LEFT_CENTER,
                        text,
                        egui::FontId::monospace(14.0),
                        color::text(),
                    );
                    let mut label_rect = rect;
                    label_rect.min.x = time.max.x + 6.0;
                    painter.with_clip_rect(label_rect).text(
                        rect.right_center(),
                        egui::Align2::RIGHT_CENTER,
                        clock.label(),
                        egui::FontId::proportional(10.5),
                        color::text_dim(),
                    );
                } else {
                    crate::widgets::fixed_text(
                        ui,
                        vec2(inner, time_size + 4.0),
                        text,
                        egui::FontId::monospace(time_size),
                        color::text(),
                        egui::Align2::CENTER_CENTER,
                    );
                    crate::widgets::fixed_text(
                        ui,
                        vec2(inner, label_h),
                        clock.label(),
                        egui::FontId::proportional(10.5),
                        color::text_dim(),
                        egui::Align2::CENTER_CENTER,
                    );
                }
            })
            .response
            .on_hover_text(tip);
    }
    // Vira o segundo na hora certa mesmo sem vídeo mexendo na tela.
    let ms = u64::from(now.timestamp_subsec_millis());
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(1000 - ms.min(999)));
}

#[cfg(test)]
mod tests {
    use super::format_duration_ms;

    #[test]
    fn duration_labels() {
        assert_eq!(format_duration_ms(250), "250 ms");
        assert_eq!(format_duration_ms(500), "0,5 s");
        assert_eq!(format_duration_ms(1000), "1 s");
        assert_eq!(format_duration_ms(1500), "1,5 s");
        assert_eq!(format_duration_ms(600), "600 ms");
    }
}
