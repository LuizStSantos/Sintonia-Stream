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
