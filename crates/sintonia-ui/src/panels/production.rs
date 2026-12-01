//! Área de produção: monitor de Preview, painel de transições e monitor de Output.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, vec2,
};
use sintonia_engine::core::state::PlaybackState;
use sintonia_engine::core::{InputId, TransitionKind};

use crate::app::SintoniaApp;
use crate::icons::Icon;
use crate::theme::color;
use crate::widgets::{
    icon_button, icon_label, paint_frame, paint_vertical_meter, seek_bar, short_time_label,
    switcher_button, tally_header, tbar, time_label,
};

const CENTER_WIDTH: f32 = 184.0;
/// Cabeçalho do monitor (rótulo + faixa de tally de 3 px com folga para o texto).
const HEADER_H: f32 = 30.0;
const MEDIA_BAR_H: f32 = 30.0;
const METER_W: f32 = 22.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Monitor {
    Preview,
    Output,
}

const GAP: f32 = 6.0;
/// Altura mínima reservada para a lista de entradas.
const MIN_INPUTS_H: f32 = 210.0;

impl SintoniaApp {
    /// Tamanho do vídeo dos monitores para uma área disponível.
    fn monitor_video_size(&self, avail: egui::Vec2) -> (f32, f32, f32) {
        let column_w = ((avail.x - CENTER_WIDTH - GAP * 2.0) / 2.0).max(240.0);
        let fmt = self.engine.format();
        let aspect = fmt.width as f32 / fmt.height.max(1) as f32;
        // Ambos os monitores têm o mesmo tamanho (reservando espaço para o medidor).
        let mut video_w = column_w - METER_W - 4.0;
        let mut video_h = video_w / aspect;
        let max_h = (avail.y - HEADER_H - MEDIA_BAR_H - 12.0).max(80.0);
        if video_h > max_h {
            video_h = max_h;
            video_w = video_h * aspect;
        }
        (column_w, video_w, video_h)
    }

    /// Altura do painel de produção dada a área total disponível.
    pub(crate) fn production_height(&self, avail: egui::Vec2) -> f32 {
        let usable = egui::vec2(avail.x - 12.0, (avail.y - MIN_INPUTS_H).max(200.0));
        let (_, _, video_h) = self.monitor_video_size(usable);
        HEADER_H + video_h + MEDIA_BAR_H + 12.0
    }

    pub(crate) fn production_area(&mut self, ui: &mut Ui) {
        let avail = ui.available_size();
        let gap = GAP;
        let (column_w, video_w, video_h) = self.monitor_video_size(avail);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui(vec2(column_w, avail.y), |ui| {
                self.monitor(ui, Monitor::Preview, column_w, video_w, video_h);
            });
            ui.allocate_ui_with_layout(
                vec2(CENTER_WIDTH, avail.y),
                Layout::top_down(Align::Min),
                |ui| self.transition_panel(ui, HEADER_H + video_h + MEDIA_BAR_H),
            );
            ui.allocate_ui(vec2(column_w, avail.y), |ui| {
                self.monitor(ui, Monitor::Output, column_w, video_w, video_h);
            });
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
                tally_header(ui, header, label, &name, tally);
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
                paint_frame(ui, rect, texture);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, color::border()),
                    StrokeKind::Outside,
                );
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
        let inner = rect.shrink2(vec2(4.0, 4.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child.set_clip_rect(inner);
        {
            let ui = &mut child;
            ui.spacing_mut().item_spacing.x = 3.0;
            let Some(info) = info else {
                ui.label(
                    RichText::new("Nenhuma entrada")
                        .color(color::text_dim())
                        .small(),
                );
                return;
            };
            if !info.kind.has_timeline() {
                // Imagem e fontes ao vivo: sem play/pause nem linha do tempo.
                icon_label(
                    ui,
                    crate::icons::kind_icon(info.kind),
                    16.0,
                    color::text_dim(),
                );
                let text = match (&info.device, &info.state) {
                    (_, PlaybackState::Error(e)) if info.kind.is_live() => {
                        format!("{} — {e} · reconectando…", info.title)
                    }
                    (Some(device), _) => format!("Ao vivo — {device}"),
                    (None, _) if info.kind.is_live() => format!("Ao vivo — {}", info.title),
                    (None, _) => format!("{} — {}", info.kind.label(), info.title),
                };
                ui.add(
                    egui::Label::new(RichText::new(text).color(color::text_dim()).small())
                        .truncate(),
                );
                return;
            }
            if icon_button(ui, Icon::SkipBack, "Voltar ao início", None).clicked() {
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
            let loop_fill = info.looping.then_some(color::accent().gamma_multiply(0.8));
            if icon_button(ui, Icon::Loop, "Repetir (loop)", loop_fill).clicked() {
                let _ = self.engine.set_looping(info.id, !info.looping);
            }
            // O tempo é medido primeiro e a barra usa só o que sobra: nunca vaza da caixa.
            let font = egui::FontId::monospace(11.0);
            let min_bar = 60.0;
            let measure = |text: &str| {
                ui.painter()
                    .layout_no_wrap(text.to_owned(), font.clone(), color::text_dim())
                    .size()
                    .x
            };
            let full = time_label(info.position, info.duration);
            let short = short_time_label(info.position, info.duration);
            // Folga fixa entre a barra e o tempo (a bolinha no fim não encosta no texto).
            const GAP: f32 = 10.0;
            let room = ui.available_width() - 12.0 - GAP;
            let text = if measure(&full) + min_bar <= room {
                full
            } else {
                short
            };
            let text_w = measure(&text);
            let bar_w = (room - text_w).max(20.0);
            if let Some(pos) = seek_bar(
                ui,
                ("seek", info.id.raw()),
                info.position,
                info.duration,
                bar_w,
            ) {
                let _ = self.engine.seek(info.id, pos);
            }
            ui.add_space(GAP);
            ui.add(
                egui::Label::new(RichText::new(text).font(font).color(color::text_dim()))
                    .wrap_mode(egui::TextWrapMode::Truncate),
            );
        }
    }

    /// Coluna central: Quick Play, Cut, 4 transições, T-bar e FTB.
    fn transition_panel(&mut self, ui: &mut Ui, height: f32) {
        Frame::new()
            .fill(color::panel())
            .stroke(Stroke::new(1.0, color::border()))
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(CENTER_WIDTH - 14.0);
                ui.set_min_height(height - 14.0);
                let w = ui.available_width();
                let transition = self.snapshot.mixer.transition;
                let auto_running = transition.is_some_and(|t| !t.manual);

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let half = (w - 4.0) / 2.0;
                    let qp_active = auto_running.then_some(color::accent());
                    if switcher_button(ui, "Quick Play", vec2(half, 34.0), qp_active)
                        .on_hover_text("Transição do Preview para o Output (Espaço)")
                        .clicked()
                    {
                        self.engine.quick_play();
                    }
                    if switcher_button(ui, "Cut", vec2(half, 34.0), None)
                        .on_hover_text("Corte seco do Preview para o Output (Enter)")
                        .clicked()
                    {
                        self.engine.cut();
                    }
                });
                ui.add_space(6.0);

                let row_h = 28.0;
                let tbar_w = 34.0;
                let settings = self.engine.settings();
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let col_w = w - tbar_w - 4.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for (slot, cfg) in settings.transitions.iter().enumerate() {
                            self.transition_row(ui, slot, *cfg, col_w, row_h, transition);
                        }
                    });
                    let tbar_h = row_h * 4.0 + 12.0;
                    let mut value = self.tbar;
                    let response = tbar(ui, &mut value, vec2(tbar_w, tbar_h));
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
                });

                ui.add_space(8.0);
                let ftb = &self.snapshot.mixer;
                let ftb_fill = if ftb.ftb_active {
                    let blink = (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
                    Some(if blink || ftb.ftb_level < 1.0 {
                        color::program()
                    } else {
                        color::program().gamma_multiply(0.6)
                    })
                } else {
                    None
                };
                if switcher_button(ui, "FTB", vec2(w, 30.0), ftb_fill)
                    .on_hover_text("Fade To Black: escurece o Output e o áudio (F)")
                    .clicked()
                {
                    self.engine.toggle_fade_to_black();
                }

                ui.add_space(8.0);
                let status = match transition {
                    Some(t) => format!(
                        "{} {}: {:.0}%",
                        if t.manual { "T-bar" } else { "Transição" },
                        t.kind.label(),
                        t.progress * 100.0
                    ),
                    None => "Pronto".to_owned(),
                };
                ui.label(RichText::new(status).small().color(color::text_dim()));
            });
    }

    fn transition_row(
        &mut self,
        ui: &mut Ui,
        slot: usize,
        cfg: sintonia_engine::core::TransitionConfig,
        width: f32,
        height: f32,
        running: Option<sintonia_engine::core::state::TransitionStatus>,
    ) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let ms_w = 46.0;
            let menu_w = 16.0;
            let btn_w = width - ms_w - menu_w - 4.0;
            let active = running
                .filter(|t| !t.manual && t.kind == cfg.kind)
                .map(|_| color::accent());
            let label = format!("{}  {}", slot + 1, cfg.kind.label());
            if switcher_button(ui, label, vec2(btn_w, height), active)
                .on_hover_text("Clique para executar esta transição")
                .clicked()
            {
                self.engine.transition_slot(slot);
            }
            let (menu_rect, menu_resp) =
                ui.allocate_exact_size(vec2(menu_w, height), Sense::click());
            let fill = if menu_resp.hovered() {
                color::button_hover()
            } else {
                color::button()
            };
            ui.painter()
                .rect_filled(menu_rect, CornerRadius::same(2), fill);
            Icon::ChevronDown.paint(ui.painter(), menu_rect.shrink(3.0), color::text());
            let menu_resp = menu_resp.on_hover_text("Escolher efeito");
            egui::Popup::menu(&menu_resp).show(|ui| {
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
            });
            let mut ms = cfg.duration_ms;
            let response = ui.add_sized(
                vec2(ms_w, height),
                egui::DragValue::new(&mut ms)
                    .range(0..=10_000)
                    .speed(10)
                    .suffix(""),
            );
            if response.changed() {
                self.update_transition(slot, cfg.kind, ms);
            }
            response.on_hover_text("Duração (ms)");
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
