//! Widgets customizados: botões de switcher, medidores, T-bar, barra de mídia.

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use sintonia_engine::core::audio::linear_to_db;
use sintonia_engine::core::automation::{TIMEZONES, timezone_is_valid, timezone_label};

use crate::icons::Icon;
use crate::theme::color;

/// Janela que abre no centro da tela e depois fica presa pelo canto de cima à
/// esquerda. Presa pelo centro, cada mudança de altura (trocar de aba, um
/// conteúdo que cresce ou encolhe) era arredondada para o pixel e a janela ia
/// descendo um pouco a cada troca (Adicionar Entrada: Arquivo ↔ NDI).
pub(crate) trait CenteredWindow {
    fn centered(self, ctx: &egui::Context, id: egui::Id, center: Pos2) -> Self;
}

impl CenteredWindow for egui::Window<'_> {
    fn centered(self, ctx: &egui::Context, id: egui::Id, center: Pos2) -> Self {
        let window = self.id(id);
        match egui::AreaState::load(ctx, id).filter(|s| s.size.is_some() && s.pivot_pos.is_some()) {
            // Já apareceu: segue de onde está (inclusive se o operador arrastou).
            Some(state) => window
                .pivot(Align2::LEFT_TOP)
                .current_pos(state.left_top_pos()),
            None => window.pivot(Align2::CENTER_CENTER).default_pos(center),
        }
    }
}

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
    icon_button_sized(ui, icon, tooltip, active, vec2(26.0, 22.0))
}

/// Botão de ícone do player (barra de mídia do Preview/Output): todos do
/// mesmo tamanho, o ícone com 14 px.
pub(crate) const PLAYER_BUTTON: Vec2 = vec2(28.0, 24.0);

/// Botão de ícone com tamanho escolhido; o ícone fica com 14 px no centro.
pub(crate) fn icon_button_sized(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    active: Option<Color32>,
    size: Vec2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    paint_button_frame(ui, rect, &response, active, true);
    let fg = if active.is_some() {
        color::on_color()
    } else {
        color::text()
    };
    let side = (size.y - 8.0).min(size.x - 12.0).clamp(8.0, 14.0);
    icon.paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(side)),
        fg,
    );
    response.on_hover_text(tooltip)
}

/// Largura do botão de ícone que abre um menu (ícone + setinha ▾).
pub(crate) const MENU_ICON_BUTTON_W: f32 = 38.0;

/// Botão de ícone que abre um menu: o ícone e a setinha ▾. Ligado (`tint`),
/// fica com a cor no ícone, na borda e num fundo leve — não é um botão
/// "aceso", só avisa que há algo ligado ali.
pub(crate) fn menu_icon_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    tint: Option<Color32>,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(MENU_ICON_BUTTON_W, 22.0), Sense::click());
    let radius = ui.style().visuals.widgets.inactive.corner_radius;
    match tint {
        Some(c) => {
            let fill = c.gamma_multiply(if response.hovered() { 0.3 } else { 0.2 });
            ui.painter().rect_filled(rect, radius, fill);
            ui.painter().rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, c.gamma_multiply(0.7)),
                StrokeKind::Inside,
            );
        }
        None => paint_button_frame(ui, rect, &response, None, true),
    }
    let fg = tint.unwrap_or_else(color::text);
    let icon_rect =
        Rect::from_center_size(pos2(rect.min.x + 14.0, rect.center().y), vec2(14.0, 14.0));
    icon.paint(ui.painter(), icon_rect, fg);
    let caret_rect =
        Rect::from_center_size(pos2(rect.max.x - 9.0, rect.center().y), vec2(9.0, 9.0));
    let caret = tint.map_or_else(color::text_dim, |c| c.gamma_multiply(0.85));
    Icon::ChevronDown.paint(ui.painter(), caret_rect, caret);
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

/// Etiqueta de estado no cabeçalho de um monitor (AO VIVO, REC, FTB,
/// transição): fica no título, nunca por cima da imagem que vai ao ar.
pub(crate) struct HeaderChip {
    pub icon: Option<Icon>,
    pub text: String,
    pub fill: Color32,
}

/// Faixa superior dos monitores ("Preview" / "Output") com a linha de tally,
/// deixando `room` px livres à direita (para um botão) e com as etiquetas
/// `chips` logo depois do rótulo.
pub(crate) fn tally_header_with_room(
    ui: &Ui,
    rect: Rect,
    label: &str,
    name: &str,
    tally: Color32,
    room: f32,
    chips: &[HeaderChip],
) {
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
    let right = rect.max.x - 8.0 - room;
    let mut x = label_rect.max.x + 10.0;
    for chip in chips {
        let galley = painter.layout_no_wrap(
            chip.text.clone(),
            crate::theme::forte(10.5),
            color::on_color(),
        );
        let icon_w = if chip.icon.is_some() { 15.0 } else { 0.0 };
        let size = galley.size() + vec2(10.0 + icon_w, 4.0);
        if x + size.x > right {
            break;
        }
        let r = Rect::from_min_size(pos2(x, mid - size.y / 2.0), size);
        painter.rect_filled(r, CornerRadius::same(4), chip.fill);
        if let Some(icon) = chip.icon {
            let s = r.height() - 6.0;
            icon.paint(
                &painter,
                Rect::from_min_size(r.min + vec2(4.0, 3.0), Vec2::splat(s)),
                color::on_color(),
            );
        }
        painter.galley(r.min + vec2(5.0 + icon_w, 2.0), galley, color::on_color());
        x = r.max.x + 5.0;
    }
    // O nome da entrada usa só o espaço que sobra à direita do rótulo e das etiquetas.
    let room = right - (x + 6.0);
    paint_fit_text(
        &painter,
        pos2(right, mid),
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

/// Linha do tempo do Preview/Output (modelo do vMix): trilho com marcas de
/// tempo, a parte já tocada em vermelho, o puxador e as marcas de entrada
/// (verde) e saída (vermelha) do trecho. Devolve a posição pedida ao clicar ou
/// soltar o puxador.
pub(crate) fn timeline_bar(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    position: Option<Duration>,
    duration: Option<Duration>,
    marks: (Option<Duration>, Option<Duration>),
    size: Vec2,
) -> Option<Duration> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let id = ui.scope_id().with(id_salt);
    let total = duration.filter(|d| !d.is_zero());
    let frac_of =
        |d: Duration| total.map_or(0.0, |t| (d.as_secs_f32() / t.as_secs_f32()).clamp(0.0, 1.0));
    let mut frac = position.map_or(0.0, frac_of);
    let inner = rect.shrink2(vec2(6.0, 0.0));
    let pointer_frac = response
        .interact_pointer_pos()
        .map(|p| ((p.x - inner.min.x) / inner.width()).clamp(0.0, 1.0));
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

    let painter = ui.painter_at(rect.expand(1.0));
    let cy = rect.center().y;
    // Marcas de tempo: espaçadas por um passo "redondo" (1 s, 5 s, 1 min…).
    if let Some(t) = total {
        let secs = t.as_secs_f32();
        let step = [
            1.0f32, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0,
        ]
        .into_iter()
        .find(|s| inner.width() / (secs / s) >= 7.0)
        .unwrap_or(3600.0);
        let mut k = 0u32;
        while (k as f32) * step <= secs {
            let x = inner.min.x + inner.width() * (k as f32 * step / secs);
            let major = k.is_multiple_of(5);
            let h = if major { 5.0 } else { 3.0 };
            painter.line_segment(
                [pos2(x, cy - 5.0 - h), pos2(x, cy - 5.0)],
                Stroke::new(1.0, color::text_faint()),
            );
            k += 1;
        }
    }
    let track = Rect::from_min_max(pos2(inner.min.x, cy - 2.5), pos2(inner.max.x, cy + 2.5));
    painter.rect_filled(track, CornerRadius::same(2), color::well());
    painter.rect_filled(
        Rect::from_min_max(
            track.min,
            pos2(track.min.x + track.width() * frac, track.max.y),
        ),
        CornerRadius::same(2),
        color::program(),
    );
    // Trecho marcado (Mark In / Mark Out).
    for (mark, tone) in [(marks.0, color::preview()), (marks.1, color::program())] {
        if let Some(m) = mark {
            let x = track.min.x + track.width() * frac_of(m);
            painter.circle_filled(pos2(x, cy + 8.0), 3.0, tone);
        }
    }
    let x = track.min.x + track.width() * frac;
    let knob = Rect::from_center_size(pos2(x, cy), vec2(9.0, 16.0));
    painter.rect_filled(knob, CornerRadius::same(2), color::text());
    painter.rect_stroke(
        knob,
        CornerRadius::same(2),
        Stroke::new(1.0, color::bg()),
        StrokeKind::Inside,
    );
    request.and_then(|f| total.map(|t| t.mul_f32(f)))
}

/// Maior retângulo com a proporção `aspect` (largura/altura) centralizado em `rect`.
pub(crate) fn fit_aspect(rect: Rect, aspect: f32) -> Rect {
    let aspect = aspect.max(0.01);
    let size = if rect.width() / rect.height().max(1.0) > aspect {
        vec2(rect.height() * aspect, rect.height())
    } else {
        vec2(rect.width(), rect.width() / aspect)
    };
    Rect::from_center_size(rect.center(), size)
}

/// Pinta uma textura preenchendo `rect` mantendo a proporção (letterbox).
/// Devolve onde a imagem ficou (sem textura, `None`).
pub(crate) fn paint_frame(
    ui: &Ui,
    rect: Rect,
    texture: Option<&egui::TextureHandle>,
) -> Option<Rect> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, color::video_black());
    let tex = texture?;
    let [w, h] = tex.resolution();
    let target = fit_aspect(rect, w as f32 / h.max(1) as f32);
    painter.image(
        tex.id(),
        target,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    Some(target)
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

/// Número com vírgula decimal e sinal de menos tipográfico ("−3,5"), como se
/// escreve no Brasil. Recebe o texto já formatado com `format!("{:.1}")`.
pub(crate) fn decimal_br(text: impl AsRef<str>) -> String {
    text.as_ref()
        .chars()
        .map(|c| match c {
            '.' => ',',
            '-' => '−',
            c => c,
        })
        .collect()
}

/// Lê um número digitado com vírgula ou ponto, com ou sem espaços e com o
/// menos tipográfico ("−3,5", "8.5").
fn parse_decimal_br(text: &str) -> Option<f64> {
    let t: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            ',' => '.',
            '−' => '-',
            c => c,
        })
        .collect();
    t.parse().ok()
}

/// Quantidade com o substantivo certo: "1 item", "3 itens", "0 itens".
pub(crate) fn plural(n: usize, um: &str, varios: &str) -> String {
    if n == 1 {
        format!("1 {um}")
    } else {
        format!("{n} {varios}")
    }
}

/// Campos numéricos com vírgula decimal ("8,5 %"); aceita digitar com
/// vírgula ou ponto. Use em todo `DragValue`/`Slider` com casas decimais.
pub(crate) trait VirgulaDecimal {
    fn virgula(self) -> Self;
}

impl VirgulaDecimal for egui::DragValue<'_> {
    fn virgula(self) -> Self {
        self.custom_formatter(|n, casas| {
            decimal_br(egui::emath::format_with_decimals_in_range(n, casas))
        })
        .custom_parser(parse_decimal_br)
    }
}

impl VirgulaDecimal for egui::Slider<'_> {
    fn virgula(self) -> Self {
        self.custom_formatter(|n, casas| {
            decimal_br(egui::emath::format_with_decimals_in_range(n, casas))
        })
        .custom_parser(parse_decimal_br)
    }
}

/// Fuso horário: menu com os fusos mais usados e um campo para digitar
/// qualquer outro da base IANA ("Europe/Lisbon"); aviso se não existir.
/// Usado na automação (horário) e nos relógios da coluna central.
pub(crate) fn timezone_picker(
    ui: &mut Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    timezone: &mut String,
) {
    ui.horizontal(|ui| {
        let known = TIMEZONES.iter().any(|(id, _)| *id == timezone.as_str());
        egui::ComboBox::from_id_salt(salt)
            .width(260.0)
            .selected_text(if known {
                timezone_label(timezone)
            } else {
                format!("Outro: {timezone}")
            })
            .show_ui(ui, |ui| {
                for (id, label) in TIMEZONES {
                    ui.selectable_value(timezone, (*id).to_owned(), *label);
                }
            });
        ui.add(
            egui::TextEdit::singleline(timezone)
                .desired_width(180.0)
                .hint_text("ou digite: Europe/Lisbon"),
        )
        .on_hover_text("Qualquer fuso da base IANA (com horário de verão automático)");
        if !timezone_is_valid(timezone) {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
            Icon::Warning.paint(ui.painter(), r, color::warning());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_no_formato_brasileiro() {
        assert_eq!(decimal_br(format!("{:.1}", -3.5)), "−3,5");
        assert_eq!(decimal_br(format!("{:+.1} dB", 12.0)), "+12,0 dB");
        assert_eq!(parse_decimal_br("−3,5"), Some(-3.5));
        assert_eq!(parse_decimal_br(" 8.5 "), Some(8.5));
        assert_eq!(parse_decimal_br("abc"), None);
    }

    #[test]
    fn plural_simples() {
        assert_eq!(plural(1, "item", "itens"), "1 item");
        assert_eq!(plural(0, "item", "itens"), "0 itens");
        assert_eq!(plural(30, "arquivo", "arquivos"), "30 arquivos");
    }
}
