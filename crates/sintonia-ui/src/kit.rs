//! Peças visuais das janelas de produção (PlayList, MultiCorder, Camadas de
//! overlay, Editor de título): cartões, etiquetas de estado, miniaturas de vídeo
//! com tally, barra de progresso e estado vazio. Tudo pelas cores do tema.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, TextureHandle, Ui, Vec2, load::SizedTexture, pos2, vec2,
};

use crate::icons::Icon;
use crate::theme::{self, color};

/// Raio dos cartões.
pub(crate) const CARD_RADIUS: u8 = 10;

/// Moldura de cartão: fundo um tom acima da janela; contorno vermelho se escolhido.
pub(crate) fn card(selected: bool) -> Frame {
    Frame::new()
        .fill(color::bg())
        .stroke(Stroke::new(
            if selected { 1.5 } else { 1.0 },
            if selected {
                color::selected()
            } else {
                color::border()
            },
        ))
        .corner_radius(CARD_RADIUS)
        .inner_margin(Margin::same(12))
}

/// Largura de uma etiqueta com `text`.
fn chip_size(painter: &egui::Painter, text: &str, font: &FontId) -> Vec2 {
    let g = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    vec2(g.size().x + 14.0, 20.0)
}

/// Etiqueta (chip) pintada a partir de `left_center`: fundo do tom bem leve,
/// contorno e texto no tom. Retorna o retângulo ocupado.
pub(crate) fn paint_chip(
    painter: &egui::Painter,
    left_center: Pos2,
    text: &str,
    tone: Color32,
) -> Rect {
    let font = theme::forte(11.0);
    let size = chip_size(painter, text, &font);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    painter.rect_filled(rect, CornerRadius::same(10), tone.gamma_multiply(0.16));
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, tone.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, tone);
    rect
}

/// Etiqueta encostada à direita em `right_center` (ex.: "9:16" num destino).
pub(crate) fn paint_chip_right(
    painter: &egui::Painter,
    right_center: Pos2,
    text: &str,
    tone: Color32,
) -> Rect {
    let size = chip_size(painter, text, &theme::forte(11.0));
    paint_chip(
        painter,
        pos2(right_center.x - size.x, right_center.y),
        text,
        tone,
    )
}

/// Selo de estado com bolinha ("● NO AR 00:12", "● PARADA").
pub(crate) fn status_pill(ui: &mut Ui, text: &str, tone: Color32, blink: bool) -> Response {
    let font = theme::forte(12.0);
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), tone);
    let size = vec2(g.size().x + 30.0, 26.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(13), tone.gamma_multiply(0.14));
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, tone.gamma_multiply(0.6)),
        StrokeKind::Inside,
    );
    let on = !blink || (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0;
    painter.circle_filled(
        pos2(rect.min.x + 13.0, rect.center().y),
        4.0,
        if on { tone } else { tone.gamma_multiply(0.35) },
    );
    painter.galley(
        pos2(rect.min.x + 23.0, rect.center().y - g.size().y / 2.0),
        g,
        tone,
    );
    if blink {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    resp
}

/// Miniatura de vídeo com cantos arredondados: imagem inteira (barras pretas se
/// precisar), contorno de tally (verde/vermelho) ou do tema; sem imagem mostra
/// o ícone `placeholder`.
pub(crate) fn video_thumb(
    ui: &Ui,
    rect: Rect,
    texture: Option<&TextureHandle>,
    tally: Option<Color32>,
    placeholder: Icon,
) {
    let radius = CornerRadius::same(6);
    let painter = ui.painter_at(rect.expand(2.0));
    painter.rect_filled(rect, radius, color::video_black());
    match texture {
        Some(tex) => {
            let [w, h] = tex.resolution();
            let aspect = w as f32 / h.max(1) as f32;
            let size = if rect.width() / rect.height() > aspect {
                vec2(rect.height() * aspect, rect.height())
            } else {
                vec2(rect.width(), rect.width() / aspect)
            };
            let target = Rect::from_center_size(rect.center(), size);
            egui::Image::from_texture(SizedTexture::from_handle(tex))
                .corner_radius(radius)
                .paint_at(ui, target);
        }
        None => {
            let s = (rect.height() * 0.42).min(28.0);
            placeholder.paint(
                &painter,
                Rect::from_center_size(rect.center(), Vec2::splat(s)),
                color::text_faint(),
            );
        }
    }
    let stroke = match tally {
        Some(c) => Stroke::new(2.0, c),
        None => Stroke::new(1.0, color::border()),
    };
    painter.rect_stroke(rect, radius, stroke, StrokeKind::Inside);
}

/// Barra de progresso fina (trilho escuro, preenchimento no tom).
pub(crate) fn progress(painter: &egui::Painter, rect: Rect, fraction: f32, tone: Color32) {
    let r = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, r, color::well());
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let fill = Rect::from_min_size(rect.min, vec2(rect.width() * f, rect.height()));
        painter.rect_filled(fill, r, tone);
    }
}

/// Estado vazio: ícone grande, título e dica, centralizados.
pub(crate) fn empty_state(ui: &mut Ui, icon: Icon, title: &str, hint: &str) {
    empty_state_in(ui, 0.0, icon, title, hint);
}

/// Altura do estado vazio (ícone, título e uma linha de dica).
const EMPTY_STATE_H: f32 = 80.0;

/// Estado vazio no meio de uma área de altura `height` (0 = só a margem de cima).
pub(crate) fn empty_state_in(ui: &mut Ui, height: f32, icon: Icon, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(((height - EMPTY_STATE_H) / 2.0).max(18.0));
        let (r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
        icon.paint(ui.painter(), r, color::text_faint());
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(title)
                .font(theme::forte(13.5))
                .color(color::text_dim()),
        );
        ui.add_space(2.0);
        ui.add(
            egui::Label::new(
                egui::RichText::new(hint)
                    .size(12.0)
                    .color(color::text_faint()),
            )
            .wrap(),
        );
        ui.add_space(18.0);
    });
}

/// Cabeçalho de coluna: rótulo em caixa alta e, à direita, um contador.
pub(crate) fn column_header(ui: &mut Ui, title: &str, count: Option<usize>) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(theme::forte(11.0))
                .color(color::text_dim()),
        );
        if let Some(n) = count {
            ui.add_space(2.0);
            let text = n.to_string();
            let painter = ui.painter();
            let g = painter.layout_no_wrap(text, theme::forte(10.5), color::text_dim());
            let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 12.0, 18.0), Sense::hover());
            ui.painter()
                .rect_filled(r, CornerRadius::same(9), color::panel_2());
            ui.painter()
                .galley(r.center() - g.size() / 2.0, g, color::text_dim());
        }
    });
}

/// Selo de número (1, 2, 3...) num círculo.
pub(crate) fn number_badge(
    painter: &egui::Painter,
    center: Pos2,
    n: usize,
    fill: Color32,
    fg: Color32,
) {
    painter.circle_filled(center, 11.0, fill);
    painter.text(
        center,
        Align2::CENTER_CENTER,
        n.to_string(),
        theme::forte(11.5),
        fg,
    );
}
