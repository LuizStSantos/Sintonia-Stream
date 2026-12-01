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

/// Faixa superior dos monitores ("PREVIEW" / "OUTPUT") com a linha de tally.
pub(crate) fn tally_header(ui: &Ui, rect: Rect, label: &str, name: &str, tally: Color32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color::panel());
    let tally_rect = Rect::from_min_max(pos2(rect.min.x, rect.max.y - 3.0), rect.max);
    painter.rect_filled(tally_rect, CornerRadius::ZERO, tally);
    let mid = rect.center().y - 1.5;
    painter.text(
        pos2(rect.min.x + 8.0, mid),
        Align2::LEFT_CENTER,
        label,
        crate::theme::titulo(14.0),
        color::text(),
    );
    painter.text(
        pos2(rect.max.x - 8.0, mid),
        Align2::RIGHT_CENTER,
        name,
        FontId::proportional(12.0),
        color::text_dim(),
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
