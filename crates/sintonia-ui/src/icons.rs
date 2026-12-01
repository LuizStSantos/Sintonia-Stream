//! Ícones vetoriais desenhados com o `Painter` do egui.
//!
//! Nenhum ícone depende de fontes: todos são geometria (polígonos, linhas e
//! arcos) em coordenadas normalizadas 0..1 dentro de um quadrado, então ficam
//! nítidos em qualquer escala/DPI e idênticos em Windows, macOS e Linux.

use std::f32::consts::{PI, TAU};

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

/// Ícones disponíveis na interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Icon {
    Play,
    Pause,
    Stop,
    SkipBack,
    Loop,
    Gear,
    Close,
    Plus,
    Record,
    Broadcast,
    Film,
    Image,
    Music,
    Folder,
    Eye,
    Warning,
    ChevronDown,
    More,
}

/// Pontos de um arco (ângulos em radianos, 0 = direita, sentido horário na tela).
fn arc(center: Pos2, radius: f32, from: f32, to: f32, segments: usize) -> Vec<Pos2> {
    (0..=segments)
        .map(|i| {
            let a = from + (to - from) * i as f32 / segments as f32;
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect()
}

impl Icon {
    /// Desenha o ícone centralizado em `rect` (usa o maior quadrado que cabe).
    pub(crate) fn paint(self, painter: &Painter, rect: Rect, color: Color32) {
        let s = rect.width().min(rect.height());
        let sq = Rect::from_center_size(rect.center(), vec2(s, s));
        let p = |x: f32, y: f32| pos2(sq.min.x + x * s, sq.min.y + y * s);
        let w = (s * 0.11).max(1.3);
        let stroke = Stroke::new(w, color);
        let c = sq.center();

        match self {
            Self::Play => {
                painter.add(Shape::convex_polygon(
                    vec![p(0.27, 0.16), p(0.84, 0.5), p(0.27, 0.84)],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Pause => {
                for x in [0.24, 0.58] {
                    painter.rect_filled(
                        Rect::from_min_max(p(x, 0.18), p(x + 0.18, 0.82)),
                        CornerRadius::same(1),
                        color,
                    );
                }
            }
            Self::Stop => {
                painter.rect_filled(
                    Rect::from_min_max(p(0.22, 0.22), p(0.78, 0.78)),
                    CornerRadius::same(1),
                    color,
                );
            }
            Self::SkipBack => {
                painter.rect_filled(
                    Rect::from_min_max(p(0.18, 0.2), p(0.3, 0.8)),
                    CornerRadius::ZERO,
                    color,
                );
                painter.add(Shape::convex_polygon(
                    vec![p(0.84, 0.18), p(0.84, 0.82), p(0.32, 0.5)],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Loop => {
                // Dois arcos opostos, cada um com a ponta de seta (↻ duplo).
                let r = s * 0.3;
                let head = s * 0.24;
                for base in [0.0f32, PI] {
                    let start = base + PI * 0.12;
                    let end = base + PI * 0.78;
                    painter.add(Shape::line(arc(c, r, start, end, 12), stroke));
                    let tip = c + vec2(end.cos(), end.sin()) * r;
                    let tangent = vec2(-end.sin(), end.cos());
                    let normal = vec2(end.cos(), end.sin());
                    painter.add(Shape::convex_polygon(
                        vec![
                            tip + tangent * head * 0.75,
                            tip + normal * head * 0.5,
                            tip - normal * head * 0.5,
                        ],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
            Self::Gear => {
                let teeth = 8;
                for i in 0..teeth {
                    let a = TAU * i as f32 / teeth as f32;
                    let dir = vec2(a.cos(), a.sin());
                    painter.line_segment(
                        [c + dir * s * 0.26, c + dir * s * 0.46],
                        Stroke::new(s * 0.15, color),
                    );
                }
                painter.circle_stroke(c, s * 0.25, Stroke::new(s * 0.15, color));
            }
            Self::Close => {
                let st = Stroke::new(w * 1.25, color);
                painter.line_segment([p(0.24, 0.24), p(0.76, 0.76)], st);
                painter.line_segment([p(0.76, 0.24), p(0.24, 0.76)], st);
            }
            Self::Plus => {
                let st = Stroke::new(w * 1.3, color);
                painter.line_segment([p(0.5, 0.16), p(0.5, 0.84)], st);
                painter.line_segment([p(0.16, 0.5), p(0.84, 0.5)], st);
            }
            Self::Record => {
                painter.circle_filled(c, s * 0.32, color);
            }
            Self::Broadcast => {
                painter.circle_filled(c, s * 0.13, color);
                for (r, a) in [(0.27, 0.32), (0.42, 0.28)] {
                    let half = PI * a;
                    painter.add(Shape::line(arc(c, s * r, -half, half, 12), stroke));
                    painter.add(Shape::line(arc(c, s * r, PI - half, PI + half, 12), stroke));
                }
            }
            Self::Film => {
                let body = Rect::from_min_max(p(0.12, 0.2), p(0.88, 0.8));
                painter.rect_stroke(body, CornerRadius::same(1), stroke, StrokeKind::Inside);
                for x in [0.3, 0.7] {
                    painter.line_segment([p(x, 0.2), p(x, 0.8)], Stroke::new(w * 0.8, color));
                }
                for y in [0.36, 0.5, 0.64] {
                    for x in [0.21, 0.79] {
                        painter.circle_filled(p(x, y), s * 0.035, color);
                    }
                }
            }
            Self::Image => {
                let frame = Rect::from_min_max(p(0.1, 0.18), p(0.9, 0.82));
                painter.rect_stroke(frame, CornerRadius::same(1), stroke, StrokeKind::Inside);
                painter.add(Shape::convex_polygon(
                    vec![p(0.2, 0.74), p(0.42, 0.42), p(0.62, 0.74)],
                    color,
                    Stroke::NONE,
                ));
                painter.add(Shape::convex_polygon(
                    vec![p(0.5, 0.74), p(0.66, 0.52), p(0.8, 0.74)],
                    color,
                    Stroke::NONE,
                ));
                painter.circle_filled(p(0.68, 0.36), s * 0.07, color);
            }
            Self::Music => {
                // Duas colcheias ligadas (♫).
                painter.circle_filled(p(0.3, 0.74), s * 0.12, color);
                painter.circle_filled(p(0.7, 0.66), s * 0.12, color);
                painter.line_segment([p(0.41, 0.74), p(0.41, 0.24)], stroke);
                painter.line_segment([p(0.81, 0.66), p(0.81, 0.16)], stroke);
                painter.add(Shape::convex_polygon(
                    vec![p(0.41, 0.24), p(0.81, 0.16), p(0.81, 0.29), p(0.41, 0.37)],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Folder => {
                painter.rect_filled(
                    Rect::from_min_max(p(0.1, 0.22), p(0.44, 0.38)),
                    CornerRadius::same(1),
                    color,
                );
                painter.rect_filled(
                    Rect::from_min_max(p(0.1, 0.32), p(0.9, 0.8)),
                    CornerRadius::same(1),
                    color,
                );
            }
            Self::Eye => {
                let n = 16;
                let mut pts: Vec<Pos2> = (0..=n)
                    .map(|i| {
                        let t = i as f32 / n as f32;
                        p(0.08 + 0.84 * t, 0.5 - 0.24 * (PI * t).sin())
                    })
                    .collect();
                pts.extend((1..n).rev().map(|i| {
                    let t = i as f32 / n as f32;
                    p(0.08 + 0.84 * t, 0.5 + 0.24 * (PI * t).sin())
                }));
                painter.add(Shape::closed_line(pts, stroke));
                painter.circle_filled(c, s * 0.12, color);
            }
            Self::Warning => {
                painter.add(Shape::convex_polygon(
                    vec![p(0.5, 0.1), p(0.94, 0.88), p(0.06, 0.88)],
                    color,
                    Stroke::NONE,
                ));
                let ink = Color32::from_rgb(0x20, 0x1a, 0x10);
                painter.line_segment([p(0.5, 0.36), p(0.5, 0.62)], Stroke::new(w * 1.1, ink));
                painter.circle_filled(p(0.5, 0.75), w * 0.65, ink);
            }
            Self::ChevronDown => {
                painter.add(Shape::line(
                    vec![p(0.24, 0.38), p(0.5, 0.64), p(0.76, 0.38)],
                    Stroke::new(w * 1.1, color),
                ));
            }
            Self::More => {
                for x in [0.24, 0.5, 0.76] {
                    painter.circle_filled(p(x, 0.5), s * 0.08, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_endpoints() {
        let pts = arc(pos2(0.0, 0.0), 1.0, 0.0, PI, 4);
        assert_eq!(pts.len(), 5);
        assert!((pts[0].x - 1.0).abs() < 1e-5);
        assert!((pts[4].x + 1.0).abs() < 1e-5);
    }
}
