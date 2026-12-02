//! Composição de quadros: transições e Fade To Black.
//!
//! Funções puras sobre quadros RGBA8, paralelizadas por linha com `rayon`.

use std::sync::Arc;

use rayon::prelude::*;
use sintonia_core::{TransitionKind, VideoFrame};

/// Curva suave (ease-in-out) usada nas transições com movimento.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Compõe a transição `kind` entre `from` (Program atual) e `to` (Preview)
/// no progresso `t` (0.0 = só `from`, 1.0 = só `to`).
pub fn compose(
    kind: TransitionKind,
    from: &Arc<VideoFrame>,
    to: &Arc<VideoFrame>,
    t: f32,
) -> Arc<VideoFrame> {
    if !from.same_size(to) {
        return Arc::clone(if t < 0.5 { from } else { to });
    }
    if t <= 0.0 {
        return Arc::clone(from);
    }
    if t >= 1.0 {
        return Arc::clone(to);
    }
    let frame = match kind {
        TransitionKind::Cut => return Arc::clone(if t < 0.5 { from } else { to }),
        TransitionKind::Fade => blend(from, to, t),
        TransitionKind::Wipe => wipe(from, to, ease_in_out(t)),
        TransitionKind::Slide => slide(from, to, ease_in_out(t)),
        TransitionKind::Zoom => zoom(from, to, ease_in_out(t)),
    };
    Arc::new(frame)
}

fn row_bytes(frame: &VideoFrame) -> usize {
    frame.width() as usize * 4
}

fn rebuild(template: &VideoFrame, data: Vec<u8>) -> VideoFrame {
    // O tamanho é sempre consistente porque `data` foi alocado a partir de `template`.
    VideoFrame::new(template.width(), template.height(), data)
        .unwrap_or_else(|_| VideoFrame::black(template.width(), template.height()))
}

/// Sobrepõe `top` (RGBA com alfa, não pré-multiplicado) em `base` com
/// intensidade `level` (0–1): camadas de overlay por cima do Program.
pub fn overlay(base: &VideoFrame, top: &VideoFrame, level: f32) -> VideoFrame {
    let level = (level.clamp(0.0, 1.0) * 256.0) as u32;
    let mut out = base.data().to_vec();
    if !base.same_size(top) || level == 0 {
        return rebuild(base, out);
    }
    let rb = row_bytes(base);
    out.par_chunks_mut(rb)
        .zip(top.data().par_chunks(rb))
        .for_each(|(o, t)| {
            for (o, t) in o.chunks_exact_mut(4).zip(t.chunks_exact(4)) {
                blend_px(o, t, level);
            }
        });
    rebuild(base, out)
}

/// Mistura um pixel `t` (RGBA com alfa) sobre `o` com intensidade `level` (0–256).
#[inline]
fn blend_px(o: &mut [u8], t: &[u8], level: u32) {
    let a = (u32::from(t[3]) * level) >> 8;
    if a == 0 {
        return;
    }
    if a >= 255 {
        o[..3].copy_from_slice(&t[..3]);
        o[3] = 255;
        return;
    }
    let ia = 255 - a;
    for c in 0..3 {
        o[c] = ((u32::from(t[c]) * a + u32::from(o[c]) * ia + 127) / 255) as u8;
    }
    o[3] = (a + u32::from(o[3]) * ia / 255).min(255) as u8;
}

/// Camada de overlay entrando/saindo com o efeito `kind` no ponto `level`
/// (0 = fora, 1 = inteira): Fade, Wipe (revela da esquerda), Slide (entra pela
/// direita) ou Zoom (cresce do centro). Cut é o mesmo que Fade sem meio-termo.
pub fn overlay_effect(
    base: &VideoFrame,
    top: &VideoFrame,
    kind: TransitionKind,
    level: f32,
) -> VideoFrame {
    if matches!(kind, TransitionKind::Cut | TransitionKind::Fade) || level >= 1.0 {
        return overlay(base, top, level);
    }
    let mut out = base.data().to_vec();
    if !base.same_size(top) || level <= 0.0 {
        return rebuild(base, out);
    }
    let t = ease_in_out(level);
    let (w, h) = (base.width() as usize, base.height() as usize);
    let rb = row_bytes(base);
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let src = top.data();
    out.par_chunks_mut(rb).enumerate().for_each(|(y, row)| {
        let sy = if kind == TransitionKind::Zoom {
            let v = cy + (y as f32 + 0.5 - cy) / t;
            if v < 0.0 || v >= h as f32 {
                return;
            }
            v as usize
        } else {
            y
        };
        let src_row = &src[sy * rb..(sy + 1) * rb];
        let (x0, x1) = match kind {
            TransitionKind::Wipe => (0, ((w as f32 * t).round() as usize).min(w)),
            TransitionKind::Slide => (((1.0 - t) * w as f32).round() as usize, w),
            _ => (0, w),
        };
        let offset = if kind == TransitionKind::Slide { x0 } else { 0 };
        for x in x0.min(w)..x1 {
            let sx = if kind == TransitionKind::Zoom {
                let v = cx + (x as f32 + 0.5 - cx) / t;
                if v < 0.0 || v >= w as f32 {
                    continue;
                }
                v as usize
            } else {
                x - offset
            };
            blend_px(
                &mut row[x * 4..x * 4 + 4],
                &src_row[sx * 4..sx * 4 + 4],
                256,
            );
        }
    });
    rebuild(base, out)
}

/// Dissolve cruzado: `a * (1 - t) + b * t`.
pub fn blend(a: &VideoFrame, b: &VideoFrame, t: f32) -> VideoFrame {
    let w = (t.clamp(0.0, 1.0) * 256.0) as u16;
    let iw = 256 - w;
    let mut out = vec![0u8; a.data().len()];
    let rb = row_bytes(a);
    out.par_chunks_mut(rb)
        .zip(a.data().par_chunks(rb))
        .zip(b.data().par_chunks(rb))
        .for_each(|((o, x), y)| {
            for ((o, &x), &y) in o.iter_mut().zip(x).zip(y) {
                *o = ((u16::from(x) * iw + u16::from(y) * w) >> 8) as u8;
            }
        });
    rebuild(a, out)
}

/// Cortina vertical que revela `b` da esquerda para a direita.
pub fn wipe(a: &VideoFrame, b: &VideoFrame, t: f32) -> VideoFrame {
    let width = a.width() as usize;
    let edge = ((width as f32) * t.clamp(0.0, 1.0)).round() as usize * 4;
    let mut out = vec![0u8; a.data().len()];
    let rb = row_bytes(a);
    out.par_chunks_mut(rb)
        .zip(a.data().par_chunks(rb))
        .zip(b.data().par_chunks(rb))
        .for_each(|((o, x), y)| {
            o[..edge].copy_from_slice(&y[..edge]);
            o[edge..].copy_from_slice(&x[edge..]);
        });
    rebuild(a, out)
}

/// `b` entra pela direita empurrando `a` para a esquerda.
pub fn slide(a: &VideoFrame, b: &VideoFrame, t: f32) -> VideoFrame {
    let width = a.width() as usize;
    let offset = ((width as f32) * t.clamp(0.0, 1.0)).round() as usize;
    let keep = (width - offset.min(width)) * 4;
    let off = offset.min(width) * 4;
    let mut out = vec![0u8; a.data().len()];
    let rb = row_bytes(a);
    out.par_chunks_mut(rb)
        .zip(a.data().par_chunks(rb))
        .zip(b.data().par_chunks(rb))
        .for_each(|((o, x), y)| {
            // Parte visível de `a` (deslocada) seguida do início de `b`.
            o[..keep].copy_from_slice(&x[off..]);
            o[keep..].copy_from_slice(&y[..off]);
        });
    rebuild(a, out)
}

/// `b` cresce a partir do centro sobre `a` (amostragem por vizinho mais próximo).
pub fn zoom(a: &VideoFrame, b: &VideoFrame, t: f32) -> VideoFrame {
    let t = t.clamp(0.0, 1.0);
    let (w, h) = (a.width() as usize, a.height() as usize);
    let sw = ((w as f32) * t).round().max(1.0) as usize;
    let sh = ((h as f32) * t).round().max(1.0) as usize;
    let x0 = (w - sw.min(w)) / 2;
    let y0 = (h - sh.min(h)) / 2;
    let rb = row_bytes(a);
    let mut out = a.data().to_vec();
    let bd = b.data();
    out.par_chunks_mut(rb).enumerate().for_each(|(y, row)| {
        if y < y0 || y >= y0 + sh {
            return;
        }
        let sy = ((y - y0) * h / sh).min(h - 1);
        let src_row = &bd[sy * rb..(sy + 1) * rb];
        for x in x0..(x0 + sw).min(w) {
            let sx = ((x - x0) * w / sw).min(w - 1);
            row[x * 4..x * 4 + 4].copy_from_slice(&src_row[sx * 4..sx * 4 + 4]);
        }
    });
    rebuild(a, out)
}

/// Escurece o quadro (Fade To Black). `level` 0 = original, 1 = preto.
pub fn darken(frame: &VideoFrame, level: f32) -> VideoFrame {
    let keep = ((1.0 - level.clamp(0.0, 1.0)) * 256.0) as u16;
    let mut out = frame.data().to_vec();
    let rb = row_bytes(frame);
    out.par_chunks_mut(rb).for_each(|row| {
        for px in row.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c = ((u16::from(*c) * keep) >> 8) as u8;
            }
        }
    });
    rebuild(frame, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn frames() -> (Arc<VideoFrame>, Arc<VideoFrame>) {
        (
            Arc::new(VideoFrame::solid(16, 8, RED)),
            Arc::new(VideoFrame::solid(16, 8, BLUE)),
        )
    }

    #[test]
    fn endpoints_return_inputs_without_copy() {
        let (a, b) = frames();
        for kind in TransitionKind::ALL {
            assert!(Arc::ptr_eq(&compose(kind, &a, &b, 0.0), &a));
            assert!(Arc::ptr_eq(&compose(kind, &a, &b, 1.0), &b));
        }
    }

    #[test]
    fn overlay_respects_alpha_and_level() {
        let base = VideoFrame::solid(4, 2, BLUE);
        // Metade transparente, metade opaca.
        let mut data = Vec::new();
        for i in 0..8 {
            data.extend_from_slice(if i % 2 == 0 { &[255, 0, 0, 0] } else { &RED });
        }
        let top = VideoFrame::new(4, 2, data).expect("quadro");
        let out = overlay(&base, &top, 1.0);
        assert_eq!(out.pixel(0, 0), Some(BLUE));
        assert_eq!(out.pixel(1, 0), Some(RED));
        // Meio fade: metade de cada cor.
        let half = overlay(&base, &top, 0.5);
        let [r, _, b, a] = half.pixel(1, 0).expect("pixel");
        assert!(
            (126..=129).contains(&r) && (126..=129).contains(&b),
            "{r} {b}"
        );
        assert_eq!(a, 255);
        // Tamanhos diferentes: fica a base.
        let other = VideoFrame::solid(2, 2, RED);
        assert_eq!(overlay(&base, &other, 1.0).pixel(0, 0), Some(BLUE));
    }

    #[test]
    fn overlay_effects_reveal_part_of_the_layer() {
        let base = VideoFrame::solid(16, 8, BLUE);
        let top = VideoFrame::solid(16, 8, RED);
        // Wipe pela metade: esquerda com a camada, direita sem.
        let wipe = overlay_effect(&base, &top, TransitionKind::Wipe, 0.5);
        assert_eq!(wipe.pixel(1, 4), Some(RED));
        assert_eq!(wipe.pixel(14, 4), Some(BLUE));
        // Slide pela metade: entra pela direita.
        let slide = overlay_effect(&base, &top, TransitionKind::Slide, 0.5);
        assert_eq!(slide.pixel(1, 4), Some(BLUE));
        assert_eq!(slide.pixel(14, 4), Some(RED));
        // Zoom pela metade: centro coberto, cantos não.
        let zoom = overlay_effect(&base, &top, TransitionKind::Zoom, 0.5);
        assert_eq!(zoom.pixel(8, 4), Some(RED));
        assert_eq!(zoom.pixel(0, 0), Some(BLUE));
        // Inteira em qualquer efeito.
        for kind in TransitionKind::ALL {
            assert_eq!(
                overlay_effect(&base, &top, kind, 1.0).pixel(0, 0),
                Some(RED)
            );
            assert_eq!(
                overlay_effect(&base, &top, kind, 0.0).pixel(0, 0),
                Some(BLUE)
            );
        }
    }

    #[test]
    fn fade_midpoint_mixes_colors() {
        let (a, b) = frames();
        let mid = compose(TransitionKind::Fade, &a, &b, 0.5);
        let [r, g, bl, al] = mid.pixel(3, 3).expect("pixel");
        assert!((126..=129).contains(&r), "r={r}");
        assert_eq!(g, 0);
        assert!((126..=129).contains(&bl), "b={bl}");
        assert_eq!(al, 255);
    }

    #[test]
    fn wipe_reveals_from_left() {
        let (a, b) = frames();
        let f = wipe(&a, &b, 0.5);
        assert_eq!(f.pixel(0, 0), Some(BLUE));
        assert_eq!(f.pixel(7, 0), Some(BLUE));
        assert_eq!(f.pixel(8, 0), Some(RED));
        assert_eq!(f.pixel(15, 7), Some(RED));
    }

    #[test]
    fn slide_pushes_left() {
        let (a, b) = frames();
        let f = slide(&a, &b, 0.25);
        assert_eq!(f.pixel(0, 0), Some(RED));
        assert_eq!(f.pixel(11, 0), Some(RED));
        assert_eq!(f.pixel(12, 0), Some(BLUE));
    }

    #[test]
    fn zoom_grows_from_center() {
        let (a, b) = frames();
        let f = zoom(&a, &b, 0.5);
        assert_eq!(f.pixel(0, 0), Some(RED));
        assert_eq!(f.pixel(8, 4), Some(BLUE));
    }

    #[test]
    fn darken_goes_to_black() {
        let (a, _) = frames();
        assert_eq!(darken(&a, 1.0).pixel(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(darken(&a, 0.0).pixel(0, 0), Some([255, 0, 0, 255]));
    }

    #[test]
    fn cut_switches_at_half() {
        let (a, b) = frames();
        assert!(Arc::ptr_eq(&compose(TransitionKind::Cut, &a, &b, 0.4), &a));
        assert!(Arc::ptr_eq(&compose(TransitionKind::Cut, &a, &b, 0.6), &b));
    }
}
