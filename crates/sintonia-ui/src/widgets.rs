//! Widgets customizados: botões de switcher, medidores, T-bar, barra de mídia.

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use sintonia_engine::core::audio::linear_to_db;
use sintonia_engine::core::time::format_hms_cs;

use crate::icons::Icon;
use crate::theme::color;

/// Fundo de botão com os visuais do tema (hover/pressionado) ou cor de destaque.
fn paint_button_frame(
    ui: &Ui,
    rect: Rect,
    response: &Response,
    active: Option<Color32>,
    enabled: bool,
) {
    let visuals = if enabled {
        ui.style().interact(response)
    } else {
        &ui.style().visuals.widgets.noninteractive
    };
    let fill = match active {
        Some(c) if response.hovered() => c.gamma_multiply(1.15),
        Some(c) => c,
        None if enabled => visuals.weak_bg_fill,
        None => color::panel(),
    };
    let stroke = match active {
        Some(c) => Stroke::new(1.0, c.gamma_multiply(1.4)),
        None => visuals.bg_stroke,
    };
    let radius = ui.style().visuals.widgets.inactive.corner_radius;
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}

/// Botão dividido: uma moldura só, duas partes clicáveis separadas por uma linha
/// "|" (ex.: Transmitir | 2/5). Cada metade acende sozinha ao passar o mouse.
/// Devolve as respostas da esquerda e da direita e os retângulos de cada uma.
pub(crate) fn split_button(
    ui: &mut Ui,
    size: Vec2,
    left_w: f32,
    active: Option<Color32>,
) -> (Response, Response, Rect, Rect) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let left_rect = Rect::from_min_size(rect.min, vec2(left_w, size.y));
    let right_rect = Rect::from_min_max(pos2(rect.min.x + left_w, rect.min.y), rect.max);
    let id = ui
        .scope_id()
        .with(("botao-dividido", rect.min.x as i32, rect.min.y as i32));
    let left = ui.interact(left_rect, id.with(0), Sense::click());
    let right = ui.interact(right_rect, id.with(1), Sense::click());
    if !ui.is_rect_visible(rect) {
        return (left, right, left_rect, right_rect);
    }
    let visuals = &ui.style().visuals.widgets;
    let radius = visuals.inactive.corner_radius;
    let (fill, stroke) = match active {
        Some(c) => (c, Stroke::new(1.0, c.gamma_multiply(1.4))),
        None => (visuals.inactive.weak_bg_fill, visuals.inactive.bg_stroke),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    // Realce só da metade sob o mouse.
    let hover = match active {
        Some(c) => c.gamma_multiply(1.15),
        None => visuals.hovered.weak_bg_fill,
    };
    let r = radius.nw;
    if left.hovered() {
        let cr = egui::CornerRadius {
            nw: r,
            sw: r,
            ne: 0,
            se: 0,
        };
        painter.rect_filled(left_rect, cr, hover);
    } else if right.hovered() {
        let cr = egui::CornerRadius {
            nw: 0,
            sw: 0,
            ne: r,
            se: r,
        };
        painter.rect_filled(right_rect, cr, hover);
    }
    // A linha "|" do meio.
    let line = if active.is_some() {
        color::on_color().gamma_multiply(0.45)
    } else {
        visuals.inactive.bg_stroke.color
    };
    let h = rect.height();
    painter.vline(
        left_rect.max.x,
        (rect.min.y + h * 0.22)..=(rect.max.y - h * 0.22),
        Stroke::new(1.0, line),
    );
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
    (left, right, left_rect, right_rect)
}

/// Ícone + texto centralizados num retângulo (conteúdo dos botões).
pub(crate) fn paint_icon_text(
    ui: &Ui,
    rect: Rect,
    icon: Option<Icon>,
    text: &str,
    font: egui::FontId,
    fg: Color32,
) {
    let painter = ui.painter_at(rect);
    let galley = painter.layout_no_wrap(text.to_owned(), font, fg);
    let icon_size = (rect.height() * 0.45).clamp(10.0, 16.0);
    let gap = if text.is_empty() || icon.is_none() {
        0.0
    } else {
        7.0
    };
    let icon_w = if icon.is_some() { icon_size } else { 0.0 };
    let total = icon_w + gap + galley.size().x;
    let x0 = rect.center().x - total / 2.0;
    if let Some(icon) = icon {
        let r = Rect::from_center_size(
            pos2(x0 + icon_size / 2.0, rect.center().y),
            Vec2::splat(icon_size),
        );
        icon.paint(&painter, r, fg);
    }
    painter.galley(
        pos2(x0 + icon_w + gap, rect.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );
}

/// Botão de tamanho fixo com ícone vetorial opcional e texto, no estilo de switcher.
/// `active` pinta o botão com a cor de destaque (ex.: vermelho = no ar).
pub(crate) fn labeled_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    text: &str,
    size: Vec2,
    active: Option<Color32>,
    enabled: bool,
) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if !ui.is_rect_visible(rect) {
        return response;
    }
    paint_button_frame(ui, rect, &response, active, enabled);
    let fg = if !enabled {
        color::text_faint()
    } else if active.is_some() {
        color::on_color()
    } else {
        color::text()
    };
    let painter = ui.painter_at(rect);
    let galley = painter.layout_no_wrap(text.to_owned(), crate::theme::forte(13.0), fg);
    let icon_size = (size.y * 0.45).clamp(10.0, 16.0);
    let gap = if text.is_empty() || icon.is_none() {
        0.0
    } else {
        7.0
    };
    let icon_w = if icon.is_some() { icon_size } else { 0.0 };
    let total = icon_w + gap + galley.size().x;
    let x0 = rect.center().x - total / 2.0;
    if let Some(icon) = icon {
        let r = Rect::from_center_size(
            pos2(x0 + icon_size / 2.0, rect.center().y),
            Vec2::splat(icon_size),
        );
        icon.paint(&painter, r, fg);
    }
    let text_pos = pos2(x0 + icon_w + gap, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_pos, galley, fg);
    response
}

/// Botão no estilo de switcher (texto apenas).
pub(crate) fn switcher_button(
    ui: &mut Ui,
    text: impl Into<String>,
    size: Vec2,
    active: Option<Color32>,
) -> Response {
    labeled_button(ui, None, &text.into(), size, active, true)
}

/// Botão pequeno de ícone (barra de mídia, caixas de entrada).
pub(crate) fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    active: Option<Color32>,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::click());
    paint_button_frame(ui, rect, &response, active, true);
    let fg = if active.is_some() {
        color::on_color()
    } else {
        color::text()
    };
    icon.paint(ui.painter(), rect.shrink2(vec2(6.0, 4.0)), fg);
    response.on_hover_text(tooltip)
}

/// Indicador com "luz" redonda + texto (ex.: REC / AO VIVO na barra superior).
pub(crate) fn indicator(ui: &mut Ui, text: &str, light: Color32, text_color: Color32) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(12.5), text_color);
    let size = vec2(12.0 + 5.0 + galley.size().x, galley.size().y.max(12.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(rect);
    let dot = Rect::from_center_size(pos2(rect.min.x + 6.0, rect.center().y), Vec2::splat(12.0));
    Icon::Record.paint(&painter, dot, light);
    painter.galley(
        pos2(rect.min.x + 17.0, rect.center().y - galley.size().y / 2.0),
        galley,
        text_color,
    );
    response
}

/// Desenha um ícone em uma área reservada no layout atual.
pub(crate) fn icon_label(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    icon.paint(&ui.painter_at(rect.expand(1.0)), rect, color);
    response
}

/// Texto de uma linha que nunca passa de `max_width`: o excesso vira "…".
/// Use sempre que um texto dinâmico (nome de entrada, erro, URL) divide
/// espaço com outros elementos.
pub(crate) fn fit_text(
    painter: &egui::Painter,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

/// Pinta `text` cortado em `max_width`, ancorado em `pos` (esquerda/direita, centro vertical).
pub(crate) fn paint_fit_text(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Rect {
    let galley = fit_text(painter, text, font, color, max_width);
    let rect = align.anchor_size(pos, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

/// Faixa superior dos monitores ("PREVIEW" / "OUTPUT") com a linha de tally.
pub(crate) fn tally_header(ui: &Ui, rect: Rect, label: &str, name: &str, tally: Color32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color::panel());
    const TALLY_H: f32 = 3.0;
    let tally_rect = Rect::from_min_max(pos2(rect.min.x, rect.max.y - TALLY_H), rect.max);
    painter.rect_filled(tally_rect, CornerRadius::ZERO, tally);
    // Texto centralizado no espaço acima da faixa (nunca encostado nela).
    let mid = rect.min.y + (rect.height() - TALLY_H) / 2.0;
    let label_rect = painter.text(
        pos2(rect.min.x + 8.0, mid),
        Align2::LEFT_CENTER,
        label,
        crate::theme::titulo(14.0),
        color::text(),
    );
    // O nome da entrada usa só o espaço que sobra à direita do rótulo.
    let room = rect.max.x - 8.0 - (label_rect.max.x + 16.0);
    paint_fit_text(
        &painter,
        pos2(rect.max.x - 8.0, mid),
        Align2::RIGHT_CENTER,
        name,
        FontId::proportional(12.0),
        color::text_dim(),
        room,
    );
}

/// Cor do medidor conforme o nível em dB.
fn meter_color(db: f32) -> Color32 {
    if db >= -3.0 {
        color::meter_red()
    } else if db >= -12.0 {
        color::meter_yellow()
    } else {
        color::meter_green()
    }
}

/// Fração (0..1) da altura do medidor para um nível linear (escala -60..0 dB).
fn meter_fraction(level: f32) -> f32 {
    ((linear_to_db(level) + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// Medidor de áudio estéreo vertical (pintado em `rect`).
pub(crate) fn paint_vertical_meter(ui: &Ui, rect: Rect, levels: [f32; 2]) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color::well());
    let gap = 2.0;
    let bar_w = (rect.width() - gap * 3.0) / 2.0;
    for (i, level) in levels.iter().enumerate() {
        let x0 = rect.min.x + gap + i as f32 * (bar_w + gap);
        let frac = meter_fraction(*level);
        let top = rect.max.y - rect.height() * frac;
        // Segmentos verde/amarelo/vermelho como nos consoles.
        for (from_db, to_db) in [(-60.0, -12.0), (-12.0, -3.0), (-3.0, 0.0)] {
            let seg_bottom = rect.max.y - rect.height() * ((from_db + 60.0) / 60.0);
            let seg_top = rect.max.y - rect.height() * ((to_db + 60.0) / 60.0);
            let y_top = seg_top.max(top);
            if y_top < seg_bottom {
                painter.rect_filled(
                    Rect::from_min_max(pos2(x0, y_top), pos2(x0 + bar_w, seg_bottom)),
                    CornerRadius::ZERO,
                    meter_color(to_db - 0.1),
                );
            }
        }
    }
    // Marcas de -12 e -3 dB.
    for db in [-12.0f32, -3.0] {
        let y = rect.max.y - rect.height() * ((db + 60.0) / 60.0);
        painter.line_segment(
            [pos2(rect.min.x, y), pos2(rect.max.x, y)],
            Stroke::new(1.0, Color32::from_black_alpha(160)),
        );
    }
}

/// Medidor estéreo horizontal fino (usado nas caixas de entrada).
pub(crate) fn paint_horizontal_meter(ui: &Ui, rect: Rect, levels: [f32; 2]) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color::well());
    let h = (rect.height() - 1.0) / 2.0;
    for (i, level) in levels.iter().enumerate() {
        let y0 = rect.min.y + i as f32 * (h + 1.0);
        let frac = meter_fraction(*level);
        let w = rect.width() * frac;
        if w > 0.0 {
            painter.rect_filled(
                Rect::from_min_size(pos2(rect.min.x, y0), vec2(w, h)),
                CornerRadius::ZERO,
                meter_color(linear_to_db(*level)),
            );
        }
    }
}

/// T-bar vertical. Arrastar de cima (0) para baixo (1) executa a transição.
/// Retorna a resposta de interação; `value` é atualizado durante o arraste.
pub(crate) fn tbar(ui: &mut Ui, value: &mut f32, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let track = Rect::from_center_size(rect.center(), vec2(8.0, rect.height() - 24.0));
    if (response.dragged() || response.clicked())
        && let Some(p) = response.interact_pointer_pos()
    {
        *value = ((p.y - track.min.y) / track.height()).clamp(0.0, 1.0);
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(7), color::panel_2());
    painter.rect_filled(track, CornerRadius::same(4), color::well());
    // Parte já percorrida.
    let fill_to = track.min.y + track.height() * *value;
    painter.rect_filled(
        Rect::from_min_max(track.min, pos2(track.max.x, fill_to)),
        CornerRadius::same(3),
        color::accent().gamma_multiply(0.7),
    );
    // Alça.
    let handle = Rect::from_center_size(pos2(rect.center().x, fill_to), vec2(size.x - 6.0, 18.0));
    let handle_fill = if response.hovered() || response.dragged() {
        Color32::from_rgb(0xF0, 0xF1, 0xF3)
    } else {
        Color32::from_rgb(0xC4, 0xC8, 0xCF)
    };
    painter.rect_filled(handle, CornerRadius::same(4), handle_fill);
    painter.line_segment(
        [
            pos2(handle.min.x + 4.0, handle.center().y),
            pos2(handle.max.x - 4.0, handle.center().y),
        ],
        Stroke::new(2.0, Color32::from_rgb(0x50, 0x50, 0x56)),
    );
    response.on_hover_text("T-bar: arraste para baixo para fazer a transição manualmente")
}

/// Barra de progresso/seek de mídia. Retorna a nova posição quando o
/// usuário clica ou solta o arraste.
pub(crate) fn seek_bar(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    position: Option<Duration>,
    duration: Option<Duration>,
    width: f32,
) -> Option<Duration> {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click_and_drag());
    let id = ui.scope_id().with(id_salt);
    let total = duration.filter(|d| !d.is_zero());
    let mut frac = match (position, total) {
        (Some(p), Some(t)) => (p.as_secs_f32() / t.as_secs_f32()).clamp(0.0, 1.0),
        _ => 0.0,
    };

    let pointer_frac = response
        .interact_pointer_pos()
        .map(|p| ((p.x - rect.min.x) / rect.width()).clamp(0.0, 1.0));
    let mut request = None;
    if total.is_some() {
        if response.dragged() {
            if let Some(f) = pointer_frac {
                frac = f;
                ui.data_mut(|d| d.insert_temp(id, f));
            }
        } else if response.drag_stopped() {
            frac = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(frac);
            request = Some(frac);
        } else if response.clicked()
            && let Some(f) = pointer_frac
        {
            frac = f;
            request = Some(f);
        }
    }

    let painter = ui.painter_at(rect);
    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), 6.0));
    painter.rect_filled(track, CornerRadius::same(3), color::well());
    painter.rect_filled(
        Rect::from_min_max(
            track.min,
            pos2(track.min.x + track.width() * frac, track.max.y),
        ),
        CornerRadius::same(3),
        color::program(),
    );
    let knob = Pos2::new(track.min.x + track.width() * frac, track.center().y);
    painter.circle_filled(knob, 6.0, color::program());
    painter.rect_stroke(
        track,
        CornerRadius::same(3),
        Stroke::new(1.0, color::border()),
        StrokeKind::Outside,
    );

    request.and_then(|f| total.map(|t| t.mul_f32(f)))
}

/// Versão curta para monitores estreitos: "00:12 / 01:00" (ou com horas).
pub(crate) fn short_time_label(position: Option<Duration>, duration: Option<Duration>) -> String {
    let fmt = |d: Duration| {
        let s = d.as_secs();
        if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        }
    };
    match (position, duration) {
        (Some(p), Some(d)) => format!("{} / {}", fmt(p), fmt(d)),
        (Some(p), None) => fmt(p),
        _ => "--:--".to_owned(),
    }
}

/// Texto "00:00:12.34 / 00:01:00.00" (ou "--" sem duração).
pub(crate) fn time_label(position: Option<Duration>, duration: Option<Duration>) -> String {
    match (position, duration) {
        (Some(p), Some(d)) => format!("{} / {}", format_hms_cs(p), format_hms_cs(d)),
        (Some(p), None) => format_hms_cs(p),
        _ => "--:--:--.--".to_owned(),
    }
}

/// Pinta uma textura preenchendo `rect` mantendo a proporção (letterbox).
pub(crate) fn paint_frame(ui: &Ui, rect: Rect, texture: Option<&egui::TextureHandle>) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::BLACK);
    if let Some(tex) = texture {
        let [w, h] = tex.size();
        let aspect = w as f32 / h.max(1) as f32;
        let mut target = rect;
        if rect.width() / rect.height() > aspect {
            target.set_width(rect.height() * aspect);
        } else {
            target.set_height(rect.width() / aspect);
        }
        let target = Rect::from_center_size(rect.center(), target.size());
        painter.image(
            tex.id(),
            target,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// Desenha a marca de uma caixa de seleção (usada nos menus e nas janelas).
pub(crate) fn paint_check_box(painter: &egui::Painter, rect: Rect, on: bool, hovered: bool) {
    if on {
        painter.rect_filled(rect, CornerRadius::same(3), color::selected());
        Icon::Check.paint(painter, rect.shrink(2.5), color::on_color());
    } else {
        let c = if hovered {
            color::text_dim()
        } else {
            color::text_faint()
        };
        painter.rect_stroke(
            rect,
            CornerRadius::same(3),
            Stroke::new(1.4, c),
            StrokeKind::Inside,
        );
    }
}

/// Linha "marca + texto" de altura fixa; o texto corta com "…" se não couber.
fn choice_row(ui: &mut Ui, text: &str) -> (Response, Rect, std::sync::Arc<egui::Galley>) {
    const MARK: f32 = 16.0;
    const GAP: f32 = 8.0;
    let font = FontId::proportional(13.5);
    let max_text_w = (ui.available_width() - MARK - GAP).max(40.0);
    let galley = fit_text(ui.painter(), text, font, color::text(), max_text_w);
    let size = vec2(
        MARK + GAP + galley.size().x,
        galley.size().y.max(MARK) + 4.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let mark = Rect::from_center_size(
        pos2(rect.min.x + MARK / 2.0, rect.center().y),
        vec2(MARK, MARK),
    );
    let text_pos = pos2(
        rect.min.x + MARK + GAP,
        rect.center().y - galley.size().y / 2.0,
    );
    if ui.is_rect_visible(rect) {
        let c = if ui.is_enabled() {
            color::text()
        } else {
            color::text_faint()
        };
        ui.painter().galley(text_pos, galley.clone(), c);
    }
    (response, mark, galley)
}

/// Caixa de seleção no visual do Sintonia (substitui `ui.checkbox`).
pub(crate) fn checkbox(ui: &mut Ui, value: &mut bool, text: &str) -> Response {
    let (mut response, mark, _) = choice_row(ui, text);
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let on = *value;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), on, text)
    });
    if ui.is_rect_visible(mark) {
        paint_check_box(
            ui.painter(),
            mark,
            on,
            response.hovered() || response.has_focus(),
        );
    }
    response
}

/// Botão de opção no visual do Sintonia (substitui `ui.radio_value`).
pub(crate) fn radio_value<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    value: T,
    text: &str,
) -> Response {
    let (mut response, mark, _) = choice_row(ui, text);
    let on = *current == value;
    if response.clicked() && !on {
        *current = value;
        response.mark_changed();
    }
    let on = response.changed() || on;
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, ui.is_enabled(), on, text)
    });
    if ui.is_rect_visible(mark) {
        let painter = ui.painter();
        let c = mark.center();
        if on {
            painter.circle_stroke(c, 7.2, Stroke::new(1.6, color::selected()));
            painter.circle_filled(c, 3.8, color::selected());
        } else {
            let hovered = response.hovered() || response.has_focus();
            let col = if hovered {
                color::text_dim()
            } else {
                color::text_faint()
            };
            painter.circle_stroke(c, 7.2, Stroke::new(1.4, col));
        }
    }
    response
}

/// Texto numa caixa de tamanho FIXO: valores que mudam a todo instante (níveis,
/// LUFS, tempos) não mudam a largura/altura do layout ao redor. Corta com "…"
/// se não couber.
pub(crate) fn fixed_text(
    ui: &mut Ui,
    size: Vec2,
    text: impl Into<String>,
    font: FontId,
    color: Color32,
    align: Align2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let anchor = align.pos_in_rect(&rect);
        paint_fit_text(ui.painter(), anchor, align, text, font, color, rect.width());
    }
    response
}
