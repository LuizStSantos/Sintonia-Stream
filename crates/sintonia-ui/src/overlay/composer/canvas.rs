//! Tela do Composer: o desenho do modelo (o mesmo renderizador que vai ao
//! ar) com quadriculado de fundo, réguas, guias, ímã e seleção por arraste.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, FontId, Mesh, Pos2, Rect, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};
use sintonia_engine::core::overlay::{Guide, OverlayLayer, OverlayModel};

use super::{Drag, HANDLE};
use crate::app::SintoniaApp;
use crate::theme::color;

/// Espessura das réguas (em cima e à esquerda da tela).
pub(super) const RULER: f32 = 18.0;
/// Lado de cada casa do quadriculado.
const CHECKER: f32 = 12.0;
/// Distância (em pixels da tela) em que o ímã puxa.
const SNAP_PX: f32 = 6.0;
/// Distância (em pixels) para pegar uma guia com o mouse.
const GUIDE_GRAB_PX: f32 = 4.0;

/// Guia sendo puxada da régua (`index` = `None`) ou arrastada.
#[derive(Debug, Clone, Copy)]
pub(super) struct GuideDrag {
    index: Option<usize>,
    vertical: bool,
}

/// Ímã: quanto mover para a borda/centro que mais se aproxima de um alvo
/// grudar nele, e qual alvo. Tudo em % da tela.
pub(super) fn snap(moving: &[f32], targets: &[f32], threshold: f32) -> Option<(f32, f32)> {
    let mut best: Option<(f32, f32)> = None;
    for m in moving {
        for t in targets {
            let d = t - m;
            if d.abs() <= threshold && best.is_none_or(|(b, _)| d.abs() < b.abs()) {
                best = Some((d, *t));
            }
        }
    }
    best
}

/// Bordas e centro de uma camada num eixo (esquerda, centro, direita).
fn edges(start: f32, size: f32) -> [f32; 3] {
    [start, start + size / 2.0, start + size]
}

impl SintoniaApp {
    /// Desenha a tela do Composer e trata mouse (escolher, mover, tamanho,
    /// guias, seleção por arraste).
    pub(super) fn composer_canvas(&mut self, ui: &mut Ui, model: &mut OverlayModel) {
        let format = self.engine.format();
        let aspect = format.width as f32 / format.height.max(1) as f32;
        let rulers = !self.overlay.composer.hide_rulers;
        let r = if rulers { RULER } else { 0.0 };
        let avail = vec2(
            ui.available_width() - r,
            // Embaixo: a barra da prévia (tocar, linha da fonte) e a das opções.
            (ui.available_height() - 92.0 - r).max(160.0),
        );
        let size = if avail.x / avail.y > aspect {
            vec2(avail.y * aspect, avail.y)
        } else {
            vec2(avail.x, avail.x / aspect)
        };
        let (outer, _) = ui.allocate_exact_size(size + vec2(r, r), Sense::hover());
        let canvas = Rect::from_min_size(outer.min + vec2(r, r), size);
        let response = ui.interact(
            canvas,
            ui.scope_id().with("composer-tela"),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(canvas);

        // ---- fundo: quadriculado (o transparente do modelo) ou liso
        if self.overlay.composer.plain_bg {
            painter.rect_filled(canvas, CornerRadius::ZERO, color::stage());
        } else {
            painter.rect_filled(canvas, CornerRadius::ZERO, color::checker_dark());
            let mut mesh = Mesh::default();
            let (cols, rows) = (
                (canvas.width() / CHECKER).ceil() as i32,
                (canvas.height() / CHECKER).ceil() as i32,
            );
            for row in 0..rows {
                for col in (row % 2..cols).step_by(2) {
                    let min = canvas.min + vec2(col as f32 * CHECKER, row as f32 * CHECKER);
                    let cell = Rect::from_min_size(min, vec2(CHECKER, CHECKER)).intersect(canvas);
                    mesh.add_colored_rect(cell, color::checker_light());
                }
            }
            painter.add(mesh);
        }
        if let Some(tex) = self.textures.composer() {
            painter.image(
                tex.id(),
                canvas,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let pct_x = |x: f32| canvas.min.x + x / 100.0 * canvas.width();
        let pct_y = |y: f32| canvas.min.y + y / 100.0 * canvas.height();
        let to_pct = |p: Pos2| {
            (
                (p.x - canvas.min.x) / canvas.width() * 100.0,
                (p.y - canvas.min.y) / canvas.height() * 100.0,
            )
        };
        let to_screen = |l: &OverlayLayer| {
            Rect::from_min_size(
                pos2(pct_x(l.x), pct_y(l.y)),
                vec2(
                    l.width / 100.0 * canvas.width(),
                    l.height / 100.0 * canvas.height(),
                ),
            )
        };

        // ---- contornos e seleção (tocando a animação, a tela fica limpa)
        let playing = self.engine.composer_playing();
        let sel = if playing {
            Vec::new()
        } else {
            self.overlay.composer.selection.clone()
        };
        let single = (sel.len() == 1).then(|| sel[0]);
        let additive = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let free = ui.input(|i| i.modifiers.alt) || self.overlay.composer.no_snap;
        for l in model.layers.iter().filter(|l| l.visible && !playing) {
            let (w, c) = if sel.contains(&l.id) {
                (1.5, color::program())
            } else {
                (1.0, color::guide())
            };
            painter.rect_stroke(
                to_screen(l),
                CornerRadius::ZERO,
                Stroke::new(w, c),
                StrokeKind::Outside,
            );
        }
        // Mais de uma camada: caixa em volta de todas (as vinculadas juntas).
        if sel.len() > 1 {
            let bounds = model
                .layers
                .iter()
                .filter(|l| l.visible && sel.contains(&l.id))
                .map(to_screen)
                .reduce(|a, b| a.union(b));
            if let Some(b) = bounds {
                painter.rect_stroke(
                    b.expand(5.0),
                    CornerRadius::same(3),
                    Stroke::new(1.0, color::program().gamma_multiply(0.7)),
                    StrokeKind::Outside,
                );
            }
        }
        if let Some(id) = single
            && let Some(l) = model.layers.iter().find(|l| l.id == id && l.visible)
        {
            painter.rect_filled(
                Rect::from_center_size(to_screen(l).max, egui::Vec2::splat(HANDLE)),
                CornerRadius::same(2),
                color::program(),
            );
        }

        // ---- guias (aparecem com as réguas)
        let guide_near = |p: Pos2, guides: &[Guide]| {
            guides.iter().position(|g| {
                if g.vertical {
                    (pct_x(g.pos) - p.x).abs() <= GUIDE_GRAB_PX
                } else {
                    (pct_y(g.pos) - p.y).abs() <= GUIDE_GRAB_PX
                }
            })
        };
        if rulers {
            for g in &model.guides {
                let line = if g.vertical {
                    [
                        pos2(pct_x(g.pos), canvas.min.y),
                        pos2(pct_x(g.pos), canvas.max.y),
                    ]
                } else {
                    [
                        pos2(canvas.min.x, pct_y(g.pos)),
                        pos2(canvas.max.x, pct_y(g.pos)),
                    ]
                };
                painter.line_segment(line, Stroke::new(1.0, color::composer_guide()));
            }
            if self.overlay.composer.guide_drag.is_none()
                && self.overlay.composer.drag.is_none()
                && let Some(p) = response.hover_pos()
                && let Some(i) = guide_near(p, &model.guides)
            {
                ui.ctx().set_cursor_icon(if model.guides[i].vertical {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
            }
        }

        // ---- réguas: em % (os mesmos números da aba Posição)
        if rulers {
            let rp = ui.painter_at(outer);
            let top = Rect::from_min_max(
                pos2(canvas.min.x, outer.min.y),
                pos2(canvas.max.x, canvas.min.y),
            );
            let left = Rect::from_min_max(
                pos2(outer.min.x, canvas.min.y),
                pos2(canvas.min.x, canvas.max.y),
            );
            rp.rect_filled(
                Rect::from_min_max(outer.min, pos2(canvas.max.x, canvas.min.y)),
                CornerRadius::ZERO,
                color::panel_2(),
            );
            rp.rect_filled(left, CornerRadius::ZERO, color::panel_2());
            let tick = Stroke::new(1.0, color::text_faint());
            let font = FontId::proportional(9.5);
            // Números a cada 10% (a cada 20% se a tela estiver pequena).
            let every = if canvas.width() * 0.1 < 34.0 { 4 } else { 2 };
            for i in 0..=20 {
                let pct = i as f32 * 5.0;
                let long = if i % 2 == 0 { 7.0 } else { 4.0 };
                let x = pct_x(pct);
                rp.line_segment([pos2(x, top.max.y - long), pos2(x, top.max.y)], tick);
                let y = pct_y(pct);
                rp.line_segment([pos2(left.max.x - long, y), pos2(left.max.x, y)], tick);
                if i % every == 0 && i < 20 {
                    let text = format!("{}", pct as i32);
                    rp.text(
                        pos2(x + 2.0, top.min.y + 1.0),
                        Align2::LEFT_TOP,
                        &text,
                        font.clone(),
                        color::text_dim(),
                    );
                    if i > 0 {
                        rp.text(
                            pos2(left.min.x + 1.0, y + 1.0),
                            Align2::LEFT_TOP,
                            &text,
                            font.clone(),
                            color::text_dim(),
                        );
                    }
                }
            }
            // Onde está o mouse, nas duas réguas.
            if let Some(p) = ui.ctx().pointer_hover_pos()
                && canvas.contains(p)
            {
                let mark = Stroke::new(1.0, color::snap_line());
                rp.line_segment([pos2(p.x, top.min.y), pos2(p.x, top.max.y)], mark);
                rp.line_segment([pos2(left.min.x, p.y), pos2(left.max.x, p.y)], mark);
            }
            // Arrastar da régua cria uma guia (de cima: horizontal; da esquerda: vertical).
            let top_r = ui
                .interact(top, ui.scope_id().with("regua-topo"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeVertical)
                .on_hover_text("Arraste para a tela: guia horizontal");
            let left_r = ui
                .interact(left, ui.scope_id().with("regua-esquerda"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal)
                .on_hover_text("Arraste para a tela: guia vertical");
            if top_r.drag_started() {
                self.overlay.composer.guide_drag = Some(GuideDrag {
                    index: None,
                    vertical: false,
                });
            }
            if left_r.drag_started() {
                self.overlay.composer.guide_drag = Some(GuideDrag {
                    index: None,
                    vertical: true,
                });
            }
        }

        // ---- mouse na tela
        let hit = |layers: &[OverlayLayer], p: Pos2| {
            layers
                .iter()
                .rev()
                .filter(|l| l.visible)
                .find(|l| to_screen(l).expand(2.0).contains(p))
                .map(|l| l.id)
        };
        // O arraste conta do ponto onde o botão foi apertado (não de onde o
        // egui percebeu o arraste, alguns pixels depois): a camada acompanha
        // o mouse sem atraso.
        if response.drag_started()
            && let Some(p) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())
        {
            let on_handle = single
                .and_then(|id| model.layers.iter().find(|l| l.id == id))
                .is_some_and(|l| {
                    Rect::from_center_size(to_screen(l).max, egui::Vec2::splat(HANDLE + 6.0))
                        .contains(p)
                });
            let target = hit(&model.layers, p);
            let guide = (rulers && !on_handle)
                .then(|| guide_near(p, &model.guides))
                .flatten();
            if let Some(i) = guide {
                self.overlay.composer.guide_drag = Some(GuideDrag {
                    index: Some(i),
                    vertical: model.guides[i].vertical,
                });
            } else if target.is_none() && !on_handle {
                // Espaço vazio: arrastar desenha a caixa que escolhe várias.
                if !additive {
                    self.overlay.composer.pick(model, None, false);
                }
                self.overlay.composer.marquee = Some(p);
            } else {
                if !on_handle {
                    let already = target.is_some_and(|id| sel.contains(&id));
                    if !already || additive {
                        self.overlay.composer.pick(model, target, additive);
                    }
                }
                let ids = self.overlay.composer.selection.clone();
                let layers: Vec<(u32, [f32; 4])> = model
                    .layers
                    .iter()
                    .filter(|l| ids.contains(&l.id))
                    .map(|l| (l.id, [l.x, l.y, l.width, l.height]))
                    .collect();
                if !layers.is_empty() {
                    self.overlay.composer.drag = Some(Drag {
                        layers,
                        resize: on_handle,
                        start: p,
                    });
                }
            }
        }

        // Camadas sendo movidas (ou o tamanho): com ímã nas guias, no centro e
        // nas bordas da tela e nas outras camadas. Alt solta o ímã.
        let mut snapped: [Option<f32>; 2] = [None, None];
        if let Some(d) = self.overlay.composer.drag.clone()
            && let Some(p) = response.interact_pointer_pos()
        {
            let mut dx = (p.x - d.start.x) / canvas.width() * 100.0;
            let mut dy = (p.y - d.start.y) / canvas.height() * 100.0;
            if !free {
                let ids: Vec<u32> = d.layers.iter().map(|(id, _)| *id).collect();
                let mut xs = vec![0.0, 50.0, 100.0];
                let mut ys = vec![0.0, 50.0, 100.0];
                if rulers {
                    for g in &model.guides {
                        if g.vertical {
                            xs.push(g.pos);
                        } else {
                            ys.push(g.pos);
                        }
                    }
                }
                for l in model
                    .layers
                    .iter()
                    .filter(|l| l.visible && !ids.contains(&l.id))
                {
                    xs.extend(edges(l.x, l.width));
                    ys.extend(edges(l.y, l.height));
                }
                let left = d.layers.iter().map(|(_, o)| o[0]).fold(f32::MAX, f32::min);
                let right = d
                    .layers
                    .iter()
                    .map(|(_, o)| o[0] + o[2])
                    .fold(f32::MIN, f32::max);
                let top = d.layers.iter().map(|(_, o)| o[1]).fold(f32::MAX, f32::min);
                let bottom = d
                    .layers
                    .iter()
                    .map(|(_, o)| o[1] + o[3])
                    .fold(f32::MIN, f32::max);
                let (moving_x, moving_y): (Vec<f32>, Vec<f32>) = if d.resize {
                    // Tamanho: só a borda direita e a de baixo se mexem.
                    (vec![right + dx], vec![bottom + dy])
                } else {
                    (
                        edges(left + dx, right - left).to_vec(),
                        edges(top + dy, bottom - top).to_vec(),
                    )
                };
                let thr_x = SNAP_PX / canvas.width() * 100.0;
                let thr_y = SNAP_PX / canvas.height() * 100.0;
                if let Some((delta, at)) = snap(&moving_x, &xs, thr_x) {
                    dx += delta;
                    snapped[0] = Some(at);
                }
                if let Some((delta, at)) = snap(&moving_y, &ys, thr_y) {
                    dy += delta;
                    snapped[1] = Some(at);
                }
            }
            let round = |v: f32| (v * 10.0).round() / 10.0;
            for (id, orig) in &d.layers {
                if let Some(l) = model.layers.iter_mut().find(|l| l.id == *id) {
                    if d.resize {
                        l.width = round((orig[2] + dx).max(1.0));
                        l.height = round((orig[3] + dy).max(1.0));
                    } else {
                        l.x = round((orig[0] + dx).clamp(-50.0, 150.0));
                        l.y = round((orig[1] + dy).clamp(-50.0, 150.0));
                    }
                }
            }
        }
        let snap_stroke = Stroke::new(1.0, color::snap_line());
        if let Some(x) = snapped[0] {
            painter.line_segment(
                [pos2(pct_x(x), canvas.min.y), pos2(pct_x(x), canvas.max.y)],
                snap_stroke,
            );
        }
        if let Some(y) = snapped[1] {
            painter.line_segment(
                [pos2(canvas.min.x, pct_y(y)), pos2(canvas.max.x, pct_y(y))],
                snap_stroke,
            );
        }

        // Caixa de seleção (arrastar num espaço vazio).
        if let Some(start) = self.overlay.composer.marquee
            && let Some(p) = ui.ctx().pointer_latest_pos()
        {
            let area = Rect::from_two_pos(start, p);
            painter.rect_filled(
                area,
                CornerRadius::ZERO,
                color::program().gamma_multiply(0.12),
            );
            painter.rect_stroke(
                area,
                CornerRadius::ZERO,
                Stroke::new(1.0, color::program()),
                StrokeKind::Inside,
            );
            if !ui.input(|i| i.pointer.primary_down()) {
                self.overlay.composer.marquee = None;
                let inside: Vec<u32> = model
                    .layers
                    .iter()
                    .filter(|l| l.visible && to_screen(l).intersects(area))
                    .map(|l| l.id)
                    .collect();
                for id in inside {
                    if !self.overlay.composer.selection.contains(&id) {
                        self.overlay.composer.pick(model, Some(id), true);
                    }
                }
            }
        }

        // Guia sendo puxada ou arrastada: solta fora da tela = apaga.
        if let Some(g) = self.overlay.composer.guide_drag
            && let Some(p) = ui.ctx().pointer_latest_pos()
        {
            let (px, py) = to_pct(p);
            let raw = if g.vertical { px } else { py };
            let thr = SNAP_PX
                / if g.vertical {
                    canvas.width()
                } else {
                    canvas.height()
                }
                * 100.0;
            // A guia gruda no centro, nas bordas e nas camadas.
            let mut targets = vec![0.0, 50.0, 100.0];
            for l in model.layers.iter().filter(|l| l.visible) {
                if g.vertical {
                    targets.extend(edges(l.x, l.width));
                } else {
                    targets.extend(edges(l.y, l.height));
                }
            }
            let pos = match snap(&[raw], &targets, thr) {
                Some((delta, _)) if !free => raw + delta,
                _ => (raw * 10.0).round() / 10.0,
            };
            let inside = canvas.expand(2.0).contains(p);
            if inside {
                let line = if g.vertical {
                    [
                        pos2(pct_x(pos), canvas.min.y),
                        pos2(pct_x(pos), canvas.max.y),
                    ]
                } else {
                    [
                        pos2(canvas.min.x, pct_y(pos)),
                        pos2(canvas.max.x, pct_y(pos)),
                    ]
                };
                painter.line_segment(line, Stroke::new(1.5, color::composer_guide()));
                painter.text(
                    line[0] + vec2(4.0, 2.0),
                    Align2::LEFT_TOP,
                    crate::widgets::decimal_br(format!("{pos:.1}%")),
                    FontId::proportional(10.5),
                    color::composer_guide(),
                );
            }
            let released = !ui.input(|i| i.pointer.primary_down());
            match g.index {
                Some(i) if i < model.guides.len() => {
                    if inside {
                        model.guides[i].pos = pos;
                    }
                    if released && !inside {
                        model.guides.remove(i);
                    }
                }
                Some(_) => {}
                None => {
                    if released && inside {
                        model.guides.push(Guide {
                            vertical: g.vertical,
                            pos,
                        });
                    }
                }
            }
            if released {
                self.overlay.composer.guide_drag = None;
            }
        }

        if response.drag_stopped() {
            self.overlay.composer.drag = None;
        }
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
        {
            self.overlay
                .composer
                .pick(model, hit(&model.layers, p), additive);
        }
        response.on_hover_text(
            "Clique: escolher (Ctrl/Shift soma) · arrastar num espaço vazio: escolher várias · \
             arrastar: mover (gruda nas guias, no centro e nas outras camadas; Alt solta) · \
             canto: tamanho · setas: ajuste fino · Ctrl+D duplica · Ctrl+G vincula · \
             Delete apaga · Ctrl+Z desfaz",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_pulls_the_nearest_edge_to_the_nearest_target() {
        // Camada de 20% com a borda esquerda em 48.5: o centro (58.5) não
        // chega a nada; a esquerda gruda no centro da tela (50).
        let moving = edges(48.5, 20.0);
        assert_eq!(snap(&moving, &[0.0, 50.0, 100.0], 2.0), Some((1.5, 50.0)));
        // Longe de tudo: não gruda.
        assert_eq!(snap(&moving, &[0.0, 100.0], 2.0), None);
        // Dois alvos perto: vence o mais perto (a direita, 68.5, vai a 69).
        assert_eq!(snap(&moving, &[50.0, 69.0], 2.0), Some((0.5, 69.0)));
    }
}
