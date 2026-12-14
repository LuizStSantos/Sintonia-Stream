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
    Headphones,
    PanelCollapse,
    PanelExpand,
    Disk,
    Paste,
    ChevronUp,
    Check,
    Keyboard,
    Info,
    Activity,
    Camera,
    Microphone,
    CaptureCard,
    Ndi,
    ColorBars,
    Refresh,
    Photo,
    Lock,
    LockOpen,
    Speaker,
    SpeakerMute,
    Monitor,
    /// Janela comum (barra de título com os três pontos).
    Window,
    Layers,
    TextT,
    Square,
    Clock,
    Trash,
    Database,
    ChevronLeft,
    ChevronRight,
    /// Duplicar (dois quadrados).
    Copy,
    /// Agrupar (elo de corrente).
    Link,
    /// Desagrupar (elo partido).
    Unlink,
    /// Tela em pé (saída vertical 9:16).
    Portrait,
    /// Todas as entradas (grade 2×2).
    Grid,
    /// Buscar (lupa).
    Search,
    /// Áreas seguras (dois quadros, um dentro do outro).
    SafeArea,
    /// Navegador (globo com meridiano e paralelos).
    Globe,
    /// Desfazer (seta curva voltando para a esquerda).
    Undo,
    /// Refazer (a mesma seta, espelhada).
    Redo,
}

/// Ícone de cada tipo de entrada (lista de entradas, menus, janela Adicionar).
pub(crate) fn kind_icon(kind: sintonia_engine::core::state::InputKind) -> Icon {
    use sintonia_engine::core::state::InputKind as K;
    match kind {
        K::Video => Icon::Film,
        K::Image => Icon::Image,
        K::Audio => Icon::Music,
        K::Camera => Icon::Camera,
        K::Blackmagic => Icon::CaptureCard,
        K::Ndi => Icon::Ndi,
        K::AudioDevice => Icon::Microphone,
        K::Generator => Icon::ColorBars,
        K::Stream => Icon::Broadcast,
        K::Title => Icon::TextT,
        K::Screen => Icon::Monitor,
        K::Browser => Icon::Globe,
    }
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
            Self::Headphones => {
                let c2 = p(0.5, 0.58);
                painter.add(Shape::line(arc(c2, s * 0.34, PI, TAU, 18), stroke));
                for (x0, x1) in [(0.1, 0.3), (0.7, 0.9)] {
                    painter.rect_filled(
                        Rect::from_min_max(p(x0, 0.54), p(x1, 0.86)),
                        CornerRadius::same(2),
                        color,
                    );
                }
            }
            Self::PanelCollapse | Self::PanelExpand => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.1, 0.18), p(0.9, 0.82)),
                    CornerRadius::same(2),
                    Stroke::new(w * 0.9, color),
                    StrokeKind::Inside,
                );
                let (line_x, pts) = if self == Self::PanelCollapse {
                    (0.64, vec![p(0.3, 0.38), p(0.44, 0.5), p(0.3, 0.62)])
                } else {
                    (0.36, vec![p(0.72, 0.38), p(0.58, 0.5), p(0.72, 0.62)])
                };
                painter.line_segment(
                    [p(line_x, 0.18), p(line_x, 0.82)],
                    Stroke::new(w * 0.9, color),
                );
                painter.add(Shape::line(pts, stroke));
            }
            Self::Disk => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.2, 0.14), p(0.8, 0.86)),
                    CornerRadius::same(3),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.2, 0.42), p(0.8, 0.42)], stroke);
                painter.circle_filled(p(0.66, 0.28), s * 0.05, color);
                painter.circle_filled(p(0.66, 0.6), s * 0.05, color);
            }
            Self::Paste => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.2, 0.2), p(0.8, 0.88)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.rect_filled(
                    Rect::from_min_max(p(0.36, 0.1), p(0.64, 0.28)),
                    CornerRadius::same(1),
                    color,
                );
            }
            Self::ChevronUp => {
                painter.add(Shape::line(
                    vec![p(0.24, 0.62), p(0.5, 0.36), p(0.76, 0.62)],
                    Stroke::new(w * 1.1, color),
                ));
            }
            Self::More => {
                for x in [0.24, 0.5, 0.76] {
                    painter.circle_filled(p(x, 0.5), s * 0.08, color);
                }
            }
            Self::Check => {
                painter.add(Shape::line(
                    vec![p(0.18, 0.52), p(0.42, 0.74), p(0.84, 0.28)],
                    Stroke::new(w * 1.25, color),
                ));
            }
            Self::Keyboard => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.06, 0.24), p(0.94, 0.78)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                for row in [0.4, 0.54] {
                    for i in 0..4 {
                        let x = 0.23 + i as f32 * 0.18;
                        painter.circle_filled(p(x, row), s * 0.045, color);
                    }
                }
                painter.line_segment([p(0.3, 0.66), p(0.7, 0.66)], stroke);
            }
            Self::Info => {
                painter.circle_stroke(c, s * 0.42, stroke);
                painter.circle_filled(p(0.5, 0.31), w * 0.7, color);
                painter.line_segment([p(0.5, 0.44), p(0.5, 0.72)], Stroke::new(w * 1.1, color));
            }
            Self::Camera => {
                // Corpo da câmera + lente/visor triangular à direita.
                painter.rect_stroke(
                    Rect::from_min_max(p(0.06, 0.28), p(0.66, 0.76)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.add(Shape::convex_polygon(
                    vec![p(0.7, 0.44), p(0.94, 0.3), p(0.94, 0.74), p(0.7, 0.6)],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Microphone => {
                painter.rect_filled(
                    Rect::from_min_max(p(0.36, 0.06), p(0.64, 0.58)),
                    CornerRadius::same((s * 0.14) as u8),
                    color,
                );
                let cup = arc(p(0.5, 0.42), s * 0.27, 0.0, PI, 12);
                painter.add(Shape::line(cup, stroke));
                painter.line_segment([p(0.5, 0.69), p(0.5, 0.88)], stroke);
                painter.line_segment([p(0.32, 0.9), p(0.68, 0.9)], stroke);
            }
            Self::CaptureCard => {
                // Placa com dois conectores BNC.
                painter.rect_stroke(
                    Rect::from_min_max(p(0.06, 0.3), p(0.94, 0.72)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                for x in [0.32, 0.68] {
                    painter.circle_stroke(p(x, 0.51), s * 0.1, stroke);
                    painter.circle_filled(p(x, 0.51), s * 0.035, color);
                }
                painter.line_segment([p(0.2, 0.72), p(0.2, 0.84)], stroke);
                painter.line_segment([p(0.8, 0.72), p(0.8, 0.84)], stroke);
            }
            Self::Ndi => {
                // Três nós ligados (rede).
                let (a, b, d) = (p(0.5, 0.2), p(0.2, 0.78), p(0.8, 0.78));
                painter.line_segment([a, b], stroke);
                painter.line_segment([a, d], stroke);
                painter.line_segment([b, d], stroke);
                for n in [a, b, d] {
                    painter.circle_filled(n, s * 0.12, color);
                }
            }
            Self::ColorBars => {
                let w = 0.88 / 4.0;
                for i in 0..4 {
                    let x = 0.06 + w * i as f32;
                    let a = [1.0, 0.75, 0.5, 0.3][i];
                    painter.rect_filled(
                        Rect::from_min_max(p(x, 0.2), p(x + w - 0.02, 0.8)),
                        CornerRadius::ZERO,
                        color.gamma_multiply(a),
                    );
                }
            }
            Self::Refresh => {
                let pts = arc(c, s * 0.32, -PI * 0.15, PI * 1.45, 18);
                painter.add(Shape::line(pts, stroke));
                // Ponta de seta no início do arco.
                let tip = c + vec2((-PI * 0.15).cos(), (-PI * 0.15).sin()) * s * 0.32;
                painter.add(Shape::convex_polygon(
                    vec![
                        tip + vec2(-s * 0.16, -s * 0.06),
                        tip + vec2(s * 0.08, -s * 0.12),
                        tip + vec2(0.0, s * 0.12),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
            Self::Speaker | Self::SpeakerMute => {
                // Caixa + cone; ondas (ligado) ou X (mudo).
                painter.add(Shape::convex_polygon(
                    vec![
                        p(0.1, 0.38),
                        p(0.28, 0.38),
                        p(0.5, 0.18),
                        p(0.5, 0.82),
                        p(0.28, 0.62),
                        p(0.1, 0.62),
                    ],
                    color,
                    Stroke::NONE,
                ));
                if self == Self::Speaker {
                    let o = p(0.5, 0.5);
                    painter.add(Shape::line(
                        arc(o, s * 0.17, -PI * 0.3, PI * 0.3, 8),
                        stroke,
                    ));
                    painter.add(Shape::line(
                        arc(o, s * 0.33, -PI * 0.3, PI * 0.3, 10),
                        stroke,
                    ));
                } else {
                    painter.line_segment([p(0.62, 0.36), p(0.9, 0.64)], stroke);
                    painter.line_segment([p(0.62, 0.64), p(0.9, 0.36)], stroke);
                }
            }
            Self::Portrait => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.3, 0.08), p(0.7, 0.92)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.44, 0.8), p(0.56, 0.8)], stroke);
            }
            Self::Grid => {
                for (x, y) in [(0.14, 0.14), (0.54, 0.14), (0.14, 0.54), (0.54, 0.54)] {
                    painter.rect_filled(
                        Rect::from_min_max(p(x, y), p(x + 0.32, y + 0.32)),
                        CornerRadius::same(1),
                        color,
                    );
                }
            }
            Self::SafeArea => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.04, 0.17), p(0.96, 0.83)),
                    CornerRadius::same(1),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.rect_stroke(
                    Rect::from_min_max(p(0.23, 0.33), p(0.77, 0.67)),
                    CornerRadius::ZERO,
                    Stroke::new(w * 0.8, color),
                    StrokeKind::Inside,
                );
            }
            Self::Search => {
                painter.circle_stroke(p(0.42, 0.42), s * 0.26, stroke);
                painter.line_segment([p(0.61, 0.61), p(0.86, 0.86)], Stroke::new(w * 1.3, color));
            }
            Self::Monitor => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.1, 0.16), p(0.9, 0.66)),
                    CornerRadius::same(1),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.line_segment([p(0.5, 0.66), p(0.5, 0.82)], stroke);
                painter.line_segment([p(0.3, 0.84), p(0.7, 0.84)], stroke);
            }
            Self::Window => {
                let frame = Rect::from_min_max(p(0.1, 0.18), p(0.9, 0.82));
                painter.rect_stroke(frame, CornerRadius::same(2), stroke, StrokeKind::Inside);
                painter.line_segment([p(0.1, 0.36), p(0.9, 0.36)], stroke);
                for x in [0.2, 0.3, 0.4] {
                    painter.circle_filled(p(x, 0.27), s * 0.03, color);
                }
            }
            Self::Layers => {
                for (dy, filled) in [(0.18, true), (0.0, false), (-0.18, false)] {
                    let pts = vec![
                        p(0.5, 0.32 - dy + 0.18),
                        p(0.9, 0.5 - dy + 0.18),
                        p(0.5, 0.68 - dy + 0.18),
                        p(0.1, 0.5 - dy + 0.18),
                    ];
                    if filled {
                        painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
                    } else {
                        painter.add(Shape::closed_line(pts, stroke));
                    }
                }
            }
            Self::TextT => {
                painter.line_segment([p(0.16, 0.2), p(0.84, 0.2)], Stroke::new(w * 1.3, color));
                painter.line_segment([p(0.5, 0.2), p(0.5, 0.84)], Stroke::new(w * 1.3, color));
            }
            Self::Square => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.16, 0.16), p(0.84, 0.84)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
            }
            Self::Clock => {
                painter.circle_stroke(c, s * 0.38, stroke);
                painter.line_segment([c, p(0.5, 0.28)], stroke);
                painter.line_segment([c, p(0.66, 0.6)], stroke);
            }
            Self::Trash => {
                painter.line_segment([p(0.14, 0.24), p(0.86, 0.24)], stroke);
                painter.line_segment([p(0.4, 0.14), p(0.6, 0.14)], stroke);
                painter.add(Shape::closed_line(
                    vec![p(0.24, 0.3), p(0.76, 0.3), p(0.7, 0.88), p(0.3, 0.88)],
                    stroke,
                ));
            }
            Self::Database => {
                let rx = s * 0.34;
                for y in [0.22, 0.5, 0.78] {
                    let r = Rect::from_center_size(p(0.5, y), vec2(rx * 2.0, s * 0.18));
                    painter.add(egui::epaint::EllipseShape::stroke(
                        r.center(),
                        r.size() / 2.0,
                        stroke,
                    ));
                }
                painter.line_segment([p(0.16, 0.22), p(0.16, 0.78)], stroke);
                painter.line_segment([p(0.84, 0.22), p(0.84, 0.78)], stroke);
            }
            Self::Copy => {
                painter.rect_stroke(
                    Rect::from_min_max(p(0.32, 0.12), p(0.88, 0.68)),
                    CornerRadius::same(2),
                    stroke,
                    StrokeKind::Inside,
                );
                painter.add(Shape::line(
                    vec![
                        p(0.24, 0.32),
                        p(0.12, 0.32),
                        p(0.12, 0.88),
                        p(0.68, 0.88),
                        p(0.68, 0.76),
                    ],
                    stroke,
                ));
            }
            Self::Link | Self::Unlink => {
                // Dois elos ovais inclinados; desagrupar separa os dois.
                let gap = if self == Self::Unlink { 0.08 } else { 0.0 };
                for (cx, cy) in [(0.36 - gap, 0.64 + gap), (0.64 + gap, 0.36 - gap)] {
                    let c = p(cx, cy);
                    let pts: Vec<Pos2> = (0..=24)
                        .map(|i| {
                            let a = i as f32 / 24.0 * TAU;
                            let (x, y) = (a.cos() * s * 0.2, a.sin() * s * 0.11);
                            // Gira 45° para ficar na diagonal.
                            let r = std::f32::consts::FRAC_1_SQRT_2;
                            c + vec2((x - y) * r, -(x + y) * r)
                        })
                        .collect();
                    painter.add(Shape::line(pts, stroke));
                }
                if self == Self::Unlink {
                    painter.line_segment([p(0.18, 0.18), p(0.3, 0.3)], stroke);
                    painter.line_segment([p(0.7, 0.7), p(0.82, 0.82)], stroke);
                }
            }
            Self::ChevronLeft | Self::ChevronRight => {
                let pts = if self == Self::ChevronLeft {
                    vec![p(0.62, 0.2), p(0.32, 0.5), p(0.62, 0.8)]
                } else {
                    vec![p(0.38, 0.2), p(0.68, 0.5), p(0.38, 0.8)]
                };
                painter.add(Shape::line(pts, Stroke::new(w * 1.2, color)));
            }
            Self::Photo => {
                painter.add(Shape::closed_line(
                    vec![
                        p(0.08, 0.32),
                        p(0.3, 0.32),
                        p(0.38, 0.18),
                        p(0.62, 0.18),
                        p(0.7, 0.32),
                        p(0.92, 0.32),
                        p(0.92, 0.82),
                        p(0.08, 0.82),
                    ],
                    stroke,
                ));
                painter.circle_stroke(p(0.5, 0.56), s * 0.15, stroke);
            }
            Self::Lock | Self::LockOpen => {
                painter.rect_filled(
                    Rect::from_min_max(p(0.2, 0.46), p(0.8, 0.9)),
                    CornerRadius::same(2),
                    color,
                );
                let (from, to) = if self == Self::Lock {
                    (PI, TAU)
                } else {
                    (PI * 1.05, PI * 1.75)
                };
                let mut pts = arc(p(0.5, 0.42), s * 0.2, from, to, 12);
                if self == Self::Lock {
                    pts.insert(0, p(0.3, 0.48));
                    pts.push(p(0.7, 0.48));
                } else {
                    pts.insert(0, p(0.3, 0.48));
                }
                painter.add(Shape::line(pts, stroke));
            }
            Self::Undo | Self::Redo => {
                // Seta que sai para a esquerda e faz a curva por cima e pela
                // direita (refazer: espelhada).
                let undo = self == Self::Undo;
                let m = |x: f32, y: f32| if undo { p(x, y) } else { p(1.0 - x, y) };
                let mut pts = vec![m(0.28, 0.36)];
                pts.extend((0..=12).map(|i| {
                    let a = -PI / 2.0 + PI * i as f32 / 12.0;
                    m(0.58 + 0.2 * a.cos(), 0.56 + 0.2 * a.sin())
                }));
                pts.push(m(0.34, 0.76));
                painter.add(Shape::line(pts, stroke));
                let mut head = vec![m(0.1, 0.36), m(0.32, 0.2), m(0.32, 0.52)];
                if !undo {
                    head.reverse();
                }
                painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
            }
            Self::Globe => {
                let r = s * 0.38;
                painter.circle_stroke(c, r, stroke);
                // Meridiano (elipse estreita) e dois paralelos.
                painter.add(egui::epaint::EllipseShape::stroke(
                    c,
                    vec2(r * 0.42, r),
                    stroke,
                ));
                painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], stroke);
                for dy in [-0.5_f32, 0.5] {
                    let y = r * dy;
                    let half = (r * r - y * y).sqrt() * 0.92;
                    painter.line_segment(
                        [c + vec2(-half, y), c + vec2(half, y)],
                        Stroke::new(w * 0.8, color),
                    );
                }
            }
            Self::Activity => {
                painter.add(Shape::line(
                    vec![
                        p(0.06, 0.52),
                        p(0.28, 0.52),
                        p(0.4, 0.22),
                        p(0.58, 0.8),
                        p(0.7, 0.52),
                        p(0.94, 0.52),
                    ],
                    stroke,
                ));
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
