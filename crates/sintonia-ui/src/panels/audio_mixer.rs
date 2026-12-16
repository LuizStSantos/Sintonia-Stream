//! Mixer de áudio no modelo do vMix: cada canal é uma caixa do mesmo tamanho
//! (número, nome, medidor, fader com escala, volume, M e A) que nunca estica.
//! Com altura para uma fileira só, o Master fica parado à esquerda e os canais
//! rolam de lado; com altura para mais (monitor em pé), as caixas descem em
//! fileiras e o espaço que sobra fica livre. Pode ser minimizado para uma
//! coluna fina só com o master.

use std::sync::Arc;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Galley, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use sintonia_engine::core::InputId;
use sintonia_engine::core::audio::{db_to_linear, linear_to_db};
use sintonia_engine::core::loudness::format_db;

use crate::app::SintoniaApp;
use crate::dialogs::{SettingsPage, loudness_color, paint_loudness_bar};
use crate::icons::Icon;
use crate::menu::{MenuItem, menu_header, menu_spacing, menu_toggle};
use crate::theme::{self, color};
use crate::widgets::{decimal_br, icon_button, paint_vertical_meter};

/// Tamanho da caixa de um canal (fixo: não estica).
const STRIP_W: f32 = 78.0;
const STRIP_H: f32 = 236.0;
/// Altura mínima da caixa quando o mixer é mais baixo que uma caixa inteira.
const MIN_STRIP_H: f32 = 150.0;
/// Largura do Master na fileira única (nas fileiras, ocupa duas colunas).
const MASTER_W: f32 = 128.0;
/// Espaço entre as caixas.
const GAP: f32 = 6.0;
/// Margem dentro da caixa.
const PAD: f32 = 5.0;
/// Alturas das partes da caixa: número, nome (2 linhas), volume e botões.
const NUMBER_H: f32 = 11.0;
const NAME_H: f32 = 26.0;
const VALUE_H: f32 = 14.0;
const BUTTON_H: f32 = 20.0;
const ROW_GAP: f32 = 4.0;
/// Largura do medidor e do fader (com a escala em dB à esquerda do trilho).
const METER_W: f32 = 12.0;
const FADER_W: f32 = 50.0;
/// Volume no topo do fader (+6 dB).
const FADER_MAX: f32 = 2.0;
/// Curva do fader: 0 dB fica a 3/4 da altura, como nas mesas de som.
const TAPER: f32 = 2.409_421;
/// Marcas do fader (dB).
const FADER_MARKS: [f32; 6] = [6.0, 0.0, -6.0, -12.0, -24.0, -40.0];

struct StripActions {
    volume: Option<f32>,
    toggle_mute: bool,
    toggle_follow: bool,
}

fn db_text(volume: f32) -> String {
    if volume <= 0.0001 {
        "−∞".to_owned()
    } else {
        decimal_br(format!("{:+.1}", linear_to_db(volume)))
    }
}

/// Posição (0 embaixo, 1 no topo) do volume linear no fader.
fn fader_pos(volume: f32) -> f32 {
    (volume.max(0.0) / FADER_MAX)
        .powf(1.0 / TAPER)
        .clamp(0.0, 1.0)
}

/// Volume linear da posição do fader.
fn fader_volume(pos: f32) -> f32 {
    FADER_MAX * pos.clamp(0.0, 1.0).powf(TAPER)
}

/// Altura do fader numa caixa de altura `box_h`.
fn fader_height(box_h: f32) -> f32 {
    (box_h - 2.0 * PAD - NUMBER_H - NAME_H - VALUE_H - BUTTON_H - 4.0 * ROW_GAP).max(40.0)
}

/// Fader vertical de mesa em `rect`: arrastar o botão muda o volume (Shift =
/// ajuste fino), duplo clique volta a 0 dB. Clicar no trilho não pula o volume
/// (no ar, um clique sem querer não pode dar um salto de som). A escala em dB
/// fica à esquerda do trilho.
fn fader(ui: &Ui, rect: Rect, id: egui::Id, volume: f32, muted: bool) -> Option<f32> {
    const CAP: Vec2 = vec2(24.0, 12.0);
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let track_x = rect.max.x - CAP.x / 2.0 - 1.0;
    let top = rect.min.y + CAP.y / 2.0;
    let bottom = rect.max.y - CAP.y / 2.0;
    let travel = (bottom - top).max(1.0);
    let y_of = |pos: f32| bottom - travel * pos;

    let mut changed = None;
    if response.double_clicked() {
        changed = Some(1.0);
    } else if response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.2
        } else {
            1.0
        };
        let mut pos = fader_pos(volume) - response.drag_delta().y * fine / travel;
        // Ímã no 0 dB.
        if (pos - 0.75).abs() < 0.008 {
            pos = 0.75;
        }
        changed = Some(if pos <= 0.0 { 0.0 } else { fader_volume(pos) });
    }
    let shown = changed.unwrap_or(volume);
    let response = response
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text(format!(
            "{} dB — arraste o botão (Shift: ajuste fino) · duplo clique: 0 dB",
            db_text(shown)
        ));

    let painter = ui.painter_at(rect.expand(2.0));
    // Trilho e o trecho "aceso" abaixo do botão.
    let rail = Rect::from_min_max(pos2(track_x - 2.0, top), pos2(track_x + 2.0, bottom));
    painter.rect_filled(rail, CornerRadius::same(2), color::well());
    let cap_y = y_of(fader_pos(shown));
    let lit = if muted {
        color::text_faint()
    } else {
        color::accent().gamma_multiply(0.45)
    };
    painter.rect_filled(
        Rect::from_min_max(pos2(rail.min.x, cap_y), rail.max),
        CornerRadius::same(2),
        lit,
    );
    // Escala: marcas (0 dB mais forte) e números; um número que encostaria
    // no anterior (fader baixo) fica só com a marca.
    let left = track_x - CAP.x / 2.0 + 2.0;
    let mut written: Vec<f32> = Vec::new();
    for db in FADER_MARKS {
        let y = y_of(fader_pos(db_to_linear(db)));
        let zero = db == 0.0;
        let (len, stroke) = if zero {
            (6.0, Stroke::new(1.5, color::text_dim()))
        } else {
            (3.0, Stroke::new(1.0, color::text_faint()))
        };
        painter.line_segment([pos2(left - len, y), pos2(left, y)], stroke);
        if written.iter().any(|w| (w - y).abs() < 10.0) {
            continue;
        }
        written.push(y);
        let text = if db > 0.0 {
            format!("+{db:.0}")
        } else {
            format!("{db:.0}").replace('-', "−")
        };
        painter.text(
            pos2(left - 9.0, y),
            Align2::RIGHT_CENTER,
            text,
            FontId::monospace(8.5),
            if zero {
                color::text_dim()
            } else {
                color::text_faint()
            },
        );
    }
    // Botão do fader: retângulo com a linha do meio, como nas mesas.
    let cap = Rect::from_center_size(pos2(track_x, cap_y), CAP);
    let active = response.dragged() || response.hovered();
    painter.rect_filled(
        cap.translate(vec2(0.0, 1.5)),
        CornerRadius::same(3),
        Color32::from_black_alpha(90),
    );
    painter.rect_filled(
        cap,
        CornerRadius::same(3),
        if active {
            color::text()
        } else {
            color::text_dim()
        },
    );
    painter.line_segment(
        [
            pos2(cap.min.x + 3.0, cap.center().y),
            pos2(cap.max.x - 3.0, cap.center().y),
        ],
        Stroke::new(2.0, color::panel()),
    );
    changed
}

/// O que um canal mostra (copiado do snapshot antes de desenhar).
struct Channel {
    id: InputId,
    number: String,
    title: String,
    levels: [f32; 2],
    volume: f32,
    muted: bool,
    /// Números das entradas que usam este áudio (o "A" segue o vídeo delas);
    /// vazio = o "A" liga/desliga pelo próprio canal.
    users: String,
    follow_video: bool,
    highlight: Option<Color32>,
}

/// Botão pequeno da caixa (M / A / Mudo), aceso com `fill`.
fn box_button(ui: &mut Ui, rect: Rect, text: &str, fill: Option<Color32>) -> egui::Response {
    ui.put(
        rect,
        egui::Button::new(RichText::new(text).size(11.0).strong())
            .fill(fill.unwrap_or(color::panel()))
            .stroke(Stroke::new(1.0, color::border())),
    )
}

/// Nome em até duas linhas, centralizado. A letra diminui (até 8,5) para a
/// palavra mais comprida caber inteira; só se nem assim couber, quebra no meio.
fn fit_name(ui: &Ui, text: &str, width: f32, tone: Color32) -> Arc<Galley> {
    let painter = ui.painter();
    let longest = |size: f32| {
        text.split_whitespace()
            .map(|w| {
                painter
                    .layout_no_wrap(w.to_owned(), theme::forte(size), tone)
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
    };
    let mut size = 10.5;
    while size > 8.5 && longest(size) > width {
        size -= 0.5;
    }
    let layout = |anywhere: bool| {
        let mut job = egui::text::LayoutJob::single_section(
            text.to_owned(),
            egui::TextFormat {
                font_id: theme::forte(size),
                color: tone,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: width,
            max_rows: 2,
            break_anywhere: anywhere,
            overflow_character: Some('…'),
        };
        job.halign = Align::Center;
        painter.layout_job(job)
    };
    let galley = layout(false);
    if galley.elided || longest(size) > width {
        layout(true)
    } else {
        galley
    }
}

/// Fundo e borda de uma caixa do mixer (a borda tem sempre a mesma largura:
/// a caixa não muda de tamanho quando o canal entra no Preview/Output).
fn paint_box(ui: &Ui, rect: Rect, highlight: Option<Color32>) {
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), color::panel_2());
    let stroke = match highlight {
        Some(c) => Stroke::new(1.5, c),
        None => Stroke::new(1.0, color::border()),
    };
    painter.rect_stroke(rect, CornerRadius::same(6), stroke, StrokeKind::Inside);
}

/// Uma caixa de canal em `rect`: número, nome, medidor + fader, volume e M/A.
fn strip(ui: &mut Ui, rect: Rect, ch: &Channel) -> StripActions {
    let mut actions = StripActions {
        volume: None,
        toggle_mute: false,
        toggle_follow: false,
    };
    paint_box(ui, rect, ch.highlight);
    let inner = rect.shrink(PAD);
    let id = egui::Id::unique(("canal-mixer", ch.id.raw()));
    let mut y = inner.min.y;

    // Número e nome.
    ui.painter().text(
        pos2(inner.center().x, y + NUMBER_H / 2.0),
        Align2::CENTER_CENTER,
        &ch.number,
        FontId::monospace(9.5),
        ch.highlight.unwrap_or(color::text_dim()),
    );
    y += NUMBER_H + ROW_GAP;
    let name_rect = Rect::from_min_size(pos2(inner.min.x, y), vec2(inner.width(), NAME_H));
    let galley = fit_name(
        ui,
        &ch.title,
        inner.width(),
        ch.highlight.unwrap_or(color::text()),
    );
    let at = pos2(
        name_rect.center().x,
        name_rect.min.y + ((NAME_H - galley.size().y) / 2.0).max(0.0),
    );
    ui.painter_at(name_rect.expand(1.0))
        .galley(at, galley, color::text());
    ui.interact(name_rect, id.with("nome"), Sense::hover())
        .on_hover_text(format!("{} {}", ch.number, ch.title));
    y += NAME_H + ROW_GAP;

    // Medidor + fader, centralizados.
    let fader_h = fader_height(rect.height());
    let group_w = METER_W + 3.0 + FADER_W;
    let x0 = inner.center().x - group_w / 2.0;
    let meter = Rect::from_min_size(pos2(x0, y), vec2(METER_W, fader_h));
    paint_vertical_meter(ui, meter, ch.levels);
    let fader_rect = Rect::from_min_size(pos2(meter.max.x + 3.0, y), vec2(FADER_W, fader_h));
    actions.volume = fader(ui, fader_rect, id.with("fader"), ch.volume, ch.muted);
    y += fader_h + ROW_GAP;

    // Volume.
    ui.painter().text(
        pos2(inner.center().x, y + VALUE_H / 2.0),
        Align2::CENTER_CENTER,
        db_text(ch.volume),
        FontId::monospace(10.5),
        if ch.muted {
            color::text_faint()
        } else {
            color::text()
        },
    );

    // M e A embaixo.
    let by = inner.max.y - BUTTON_H;
    let bw = (inner.width() - 4.0) / 2.0;
    let m_rect = Rect::from_min_size(pos2(inner.min.x, by), vec2(bw, BUTTON_H));
    let a_rect = Rect::from_min_size(pos2(inner.max.x - bw, by), vec2(bw, BUTTON_H));
    if box_button(ui, m_rect, "M", ch.muted.then(color::program))
        .on_hover_text("Silenciar")
        .clicked()
    {
        actions.toggle_mute = true;
    }
    let lit = ch.follow_video || !ch.users.is_empty();
    let a = box_button(
        ui,
        a_rect,
        "A",
        lit.then(|| color::preview().gamma_multiply(0.8)),
    );
    if ch.users.is_empty() {
        if a.on_hover_text("Áudio automático: só toca quando a entrada está no Output")
            .clicked()
        {
            actions.toggle_follow = true;
        }
    } else {
        a.on_hover_text(format!(
            "Segue as entradas {}: toca enquanto qualquer uma delas está no Output \
             (trocar entre elas não corta o som)",
            ch.users
        ));
    }
    actions
}

/// Espaço ocupado por uma barra de rolagem fina.
fn scroll_bar_room(ui: &Ui) -> f32 {
    let s = ui.spacing().scroll;
    s.bar_width + s.bar_inner_margin + s.bar_outer_margin
}

impl SintoniaApp {
    /// Botão de fone: liga/desliga a saída de áudio no computador.
    fn monitor_button(&mut self, ui: &mut Ui) {
        let m = self.snapshot.monitor.clone();
        let fill = if m.error.is_some() && m.enabled {
            Some(color::warning())
        } else if m.enabled {
            Some(color::preview().gamma_multiply(0.85))
        } else {
            None
        };
        let tip = match (&m.error, m.enabled) {
            (_, false) => "Ouvir no computador: desligado (clique para ligar)".to_owned(),
            (Some(e), true) => format!("Problema na saída de áudio ({}): {e}", m.device),
            (None, true) => format!("Ouvindo no computador: {}", m.device),
        };
        let response = icon_button(ui, Icon::Headphones, &tip, fill);
        if response.clicked()
            && let Err(e) = self.engine.set_monitor_enabled(!m.enabled)
        {
            self.toasts.error(format!("Saída de áudio: {e}"));
        }
        response.context_menu(|ui| {
            menu_spacing(ui);
            menu_header(ui, &format!("Saída: {}", m.device));
            let mut enabled = m.enabled;
            if menu_toggle(ui, &mut enabled, "Ouvir no computador").changed()
                && let Err(e) = self.engine.set_monitor_enabled(enabled)
            {
                self.toasts.error(format!("Saída de áudio: {e}"));
            }
            if MenuItem::new("Escolher dispositivo…")
                .icon(Icon::Gear)
                .show(ui)
                .clicked()
            {
                ui.close();
                self.open_settings(SettingsPage::Audio);
            }
        });
    }

    /// Canais do mixer: entradas com som (a câmera com o áudio de outra entrada
    /// não tem canal: o som dela está no canal do microfone, que segue todas as
    /// câmeras dele).
    fn mixer_channels(&self) -> Vec<Channel> {
        let mixer = &self.snapshot.mixer;
        let inputs = &self.snapshot.inputs;
        inputs
            .iter()
            .filter(|i| i.has_audio && i.audio_from.is_none())
            .map(|info| {
                let is = |id: Option<InputId>| {
                    id.is_some_and(|id| id == info.id || info.audio_users.contains(&id))
                };
                let highlight = if is(mixer.program) {
                    Some(color::program())
                } else if is(mixer.preview) {
                    Some(color::preview())
                } else {
                    None
                };
                let users = info
                    .audio_users
                    .iter()
                    .filter_map(|u| inputs.iter().find(|i| i.id == *u))
                    .map(|i| i.number.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                Channel {
                    id: info.id,
                    number: info.number.to_string(),
                    title: info.title.clone(),
                    levels: info.levels,
                    volume: info.volume,
                    muted: info.muted,
                    users,
                    follow_video: info.audio_follow_video,
                    highlight,
                }
            })
            .collect()
    }

    pub(crate) fn audio_mixer(&mut self, ui: &mut Ui) {
        let l = self.snapshot.mixer.loudness;
        ui.horizontal(|ui| {
            let wide = ui.available_width() >= 340.0;
            ui.add(
                egui::Label::new(
                    RichText::new("MIXER DE ÁUDIO")
                        .small()
                        .strong()
                        .color(color::text_dim()),
                )
                .truncate(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::PanelCollapse, "Minimizar o mixer de áudio", None)
                    .clicked()
                {
                    self.mixer_collapsed = true;
                }
                self.monitor_button(ui);
                if wide && let Some(cfg) = l.config {
                    let chip = format!(
                        "{} {} {}",
                        cfg.standard.label(),
                        format_db(Some(cfg.target.integrated_lufs)),
                        cfg.standard.unit()
                    );
                    if ui
                        .add(egui::Button::new(RichText::new(chip).small()).frame(false))
                        .on_hover_text("Padrão de loudness do master — clique para configurar")
                        .clicked()
                    {
                        self.open_settings(SettingsPage::Audio);
                    }
                }
            });
        });
        ui.separator();
        // Barra de rolagem fina e sólida (não cobre as caixas).
        ui.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let channels = self.mixer_channels();
        let area = ui.available_size();
        let cols = ((area.x + GAP) / (STRIP_W + GAP)).floor() as usize;
        let rows_fit = ((area.y + GAP) / (STRIP_H + GAP)).floor() as usize;
        let actions = if rows_fit >= 2 && cols >= 2 {
            self.mixer_grid(ui, &channels, area)
        } else {
            self.mixer_row(ui, &channels, area)
        };
        for (ch, a) in channels.iter().zip(actions) {
            if let Some(v) = a.volume {
                let _ = self.engine.set_volume(ch.id, v);
            }
            if a.toggle_mute {
                let _ = self.engine.set_muted(ch.id, !ch.muted);
            }
            if a.toggle_follow {
                let _ = self.engine.set_audio_follow_video(ch.id, !ch.follow_video);
            }
        }
    }

    /// Uma fileira: o Master parado à esquerda e os canais rolando de lado.
    fn mixer_row(&mut self, ui: &mut Ui, channels: &[Channel], area: Vec2) -> Vec<StripActions> {
        let content_w = channels.len() as f32 * (STRIP_W + GAP);
        let room_w = area.x - MASTER_W - 2.0 * GAP - 1.0;
        let bar = if content_w - GAP > room_w {
            scroll_bar_room(ui)
        } else {
            0.0
        };
        let box_h = (area.y - bar).clamp(MIN_STRIP_H, STRIP_H);
        let mut actions = Vec::new();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let (master, _) = ui.allocate_exact_size(vec2(MASTER_W, box_h), Sense::hover());
            self.master_box(ui, master);
            ui.add(egui::Separator::default().vertical().spacing(0.0));
            if channels.is_empty() {
                // Coluna própria: na fileira o texto quebrado sai justificado.
                let w = ui.available_width().min(220.0);
                ui.allocate_ui_with_layout(
                    vec2(w, box_h),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.add_space(12.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new("As entradas com som aparecem aqui.")
                                    .small()
                                    .color(color::text_faint()),
                            )
                            .wrap(),
                        );
                    },
                );
                return;
            }
            ScrollArea::horizontal()
                .id_salt("mixer-canais")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (all, _) =
                        ui.allocate_exact_size(vec2(content_w - GAP, box_h), Sense::hover());
                    for (i, ch) in channels.iter().enumerate() {
                        let x = all.min.x + i as f32 * (STRIP_W + GAP);
                        let rect = Rect::from_min_size(pos2(x, all.min.y), vec2(STRIP_W, box_h));
                        actions.push(strip(ui, rect, ch));
                    }
                });
        });
        actions
    }

    /// Fileiras (altura para duas caixas ou mais, como no monitor em pé): o
    /// Master ocupa as duas primeiras colunas e os canais seguem em grade, no
    /// meio. As caixas não esticam: o espaço que sobra embaixo fica livre.
    fn mixer_grid(&mut self, ui: &mut Ui, channels: &[Channel], area: Vec2) -> Vec<StripActions> {
        let shape = |width: f32| {
            let cols = (((width + GAP) / (STRIP_W + GAP)).floor() as usize).max(2);
            let rows = (channels.len() + 2).div_ceil(cols);
            (cols, rows as f32 * (STRIP_H + GAP) - GAP)
        };
        let (mut cols, mut content_h) = shape(area.x);
        if content_h > area.y {
            // Vai rolar de cima a baixo: a barra ocupa um pouco da largura.
            (cols, content_h) = shape(area.x - scroll_bar_room(ui));
        }
        let grid_w = cols as f32 * (STRIP_W + GAP) - GAP;
        let mut actions = Vec::new();
        ScrollArea::vertical()
            .id_salt("mixer-fileiras")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let (all, _) = ui.allocate_exact_size(vec2(width, content_h), Sense::hover());
                let x0 = all.min.x + ((width - grid_w) / 2.0).max(0.0).floor();
                let cell = |slot: usize, span: usize| {
                    let (row, col) = (slot / cols, slot % cols);
                    Rect::from_min_size(
                        pos2(
                            x0 + col as f32 * (STRIP_W + GAP),
                            all.min.y + row as f32 * (STRIP_H + GAP),
                        ),
                        vec2(span as f32 * (STRIP_W + GAP) - GAP, STRIP_H),
                    )
                };
                self.master_box(ui, cell(0, 2));
                if channels.is_empty() {
                    // `ui.put` justifica o texto (palavras espaçadas numa
                    // coluna estreita); aqui ele fica centralizado normal.
                    let hint = cell(2, cols.saturating_sub(2).max(1)).shrink(6.0);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(hint)
                            .layout(egui::Layout::top_down(egui::Align::Center)),
                        |ui| {
                            ui.add_space(12.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("As entradas com som aparecem aqui.")
                                        .small()
                                        .color(color::text_faint()),
                                )
                                .wrap(),
                            );
                        },
                    );
                }
                for (i, ch) in channels.iter().enumerate() {
                    actions.push(strip(ui, cell(i + 2, 1), ch));
                }
            });
        actions
    }

    /// Caixa do Master em `rect`: pico, loudness de curto prazo com a faixa do
    /// alvo, fader com a escala em dB, as leituras e o Mudo.
    fn master_box(&mut self, ui: &mut Ui, rect: Rect) {
        let mixer = self.snapshot.mixer.clone();
        let l = mixer.loudness;
        let lufs_meter = self.engine.settings().audio.master_meter_lufs;
        paint_box(ui, rect, None);
        let inner = rect.shrink(PAD);
        let id = egui::Id::unique("master-mixer");
        let mut y = inner.min.y;

        // Cabeçalho na altura do número + nome dos canais: os faders alinham.
        let head_h = NUMBER_H + ROW_GAP + NAME_H;
        ui.painter().text(
            pos2(inner.min.x + 2.0, y + head_h / 2.0),
            Align2::LEFT_CENTER,
            "MASTER",
            theme::forte(11.0),
            color::accent(),
        );
        let lufs_rect =
            Rect::from_center_size(pos2(inner.max.x - 20.0, y + head_h / 2.0), vec2(40.0, 18.0));
        if ui
            .put(
                lufs_rect,
                egui::Button::new(RichText::new("LUFS").size(10.0))
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .fill(color::panel())
                    .stroke(Stroke::new(1.0, color::border())),
            )
            .on_hover_text("Abrir o painel de loudness do master")
            .clicked()
        {
            self.dialogs.loudness = true;
        }
        y += head_h + ROW_GAP;

        // Pico + loudness + fader, centralizados.
        let fader_h = fader_height(rect.height());
        let loud_w = if lufs_meter { 8.0 + 4.0 } else { 0.0 };
        let group_w = METER_W + 2.0 + 4.0 + loud_w + FADER_W;
        let mut x = inner.center().x - group_w / 2.0;
        let meter = Rect::from_min_size(pos2(x, y), vec2(METER_W + 2.0, fader_h));
        paint_vertical_meter(ui, meter, mixer.master_levels);
        x = meter.max.x + 4.0;
        if lufs_meter {
            let bar = Rect::from_min_size(pos2(x, y), vec2(8.0, fader_h));
            let target = l
                .config
                .map(|c| (c.target.integrated_lufs, c.target.tolerance_lu));
            paint_loudness_bar(ui, bar, l.short_term, target);
            x = bar.max.x + 4.0;
        }
        let fader_rect = Rect::from_min_size(pos2(x, y), vec2(FADER_W, fader_h));
        if let Some(v) = fader(
            ui,
            fader_rect,
            id.with("fader"),
            mixer.master_volume,
            mixer.master_muted,
        ) {
            self.engine.set_master_volume(v);
        }
        y += fader_h + ROW_GAP;

        // Leituras.
        let mid = y + VALUE_H / 2.0;
        if lufs_meter {
            ui.painter().text(
                pos2(inner.min.x + 2.0, mid),
                Align2::LEFT_CENTER,
                format!("I {}", format_db(l.integrated)),
                FontId::monospace(12.0),
                loudness_color(l.in_target()),
            );
            ui.painter().text(
                pos2(inner.max.x - 2.0, mid),
                Align2::RIGHT_CENTER,
                format!("TP {}", format_db(l.true_peak_dbtp)),
                FontId::monospace(9.5),
                color::text_dim(),
            );
        } else {
            ui.painter().text(
                pos2(inner.center().x, mid),
                Align2::CENTER_CENTER,
                db_text(mixer.master_volume),
                FontId::monospace(10.5),
                color::text(),
            );
        }

        // Mudo.
        let mute = Rect::from_min_max(pos2(inner.min.x, inner.max.y - BUTTON_H), inner.max);
        if box_button(ui, mute, "Mudo", mixer.master_muted.then(color::program))
            .on_hover_text("Silenciar o master (tudo o que sai)")
            .clicked()
        {
            self.engine.set_master_muted(!mixer.master_muted);
        }
    }

    /// Mixer minimizado: só o master, o loudness integrado e o botão de abrir.
    pub(crate) fn audio_mixer_collapsed(&mut self, ui: &mut Ui) {
        let mixer = self.snapshot.mixer.clone();
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            if icon_button(ui, Icon::PanelExpand, "Abrir o mixer de áudio", None).clicked() {
                self.mixer_collapsed = false;
            }
            self.monitor_button(ui);
            ui.label(
                RichText::new("MST")
                    .size(10.0)
                    .strong()
                    .color(color::accent()),
            );
            let h = (ui.available_height() - 26.0).max(40.0);
            let (meter, response) = ui.allocate_exact_size(vec2(18.0, h), Sense::click());
            paint_vertical_meter(ui, meter, mixer.master_levels);
            if response
                .on_hover_text("Painel de loudness do master")
                .clicked()
            {
                self.dialogs.loudness = true;
            }
            let l = mixer.loudness;
            let short = l
                .integrated
                .map_or("—".to_owned(), |v| format!("{:.0}", v).replace('-', "−"));
            ui.label(
                RichText::new(short)
                    .font(theme::forte(11.0))
                    .color(loudness_color(l.in_target())),
            );
        });
    }
}
