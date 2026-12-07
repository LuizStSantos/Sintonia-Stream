//! Saída vertical 9:16: transforma o quadro deitado do Output num quadro em
//! pé, nos modelos Recorte, Fundo desfocado e Fundo da marca.
//!
//! Funções puras sobre quadros RGBA8 (paralelizadas por linha com `rayon`). A
//! engine chama numa thread própria — nunca na thread do mixer.

use rayon::prelude::*;
use sintonia_core::VideoFrame;
use sintonia_core::vertical::{VerticalModel, VerticalSettings};

/// Retângulo em pixels (pode ser fracionário na origem).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn whole(frame: &VideoFrame) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: frame.width() as f32,
            h: frame.height() as f32,
        }
    }
}

/// Desenha `src` em pé num quadro `width`×`height` segundo `look`.
/// `background` é a arte do "Fundo da marca" (qualquer tamanho; é ajustada
/// para cobrir a tela). Sem arte, usa a cor de `look`.
pub fn render(
    src: &VideoFrame,
    width: u32,
    height: u32,
    look: &VerticalSettings,
    background: Option<&VideoFrame>,
) -> VideoFrame {
    let (w, h) = (width.max(2) as usize, height.max(2) as usize);
    let mut out = vec![0u8; w * h * 4];
    match look.model {
        VerticalModel::Recorte => {
            let crop = crop_area(src, w, h, look.crop_center);
            scale_into(&mut out, w, h, (0, h), src, crop, 1.0);
        }
        VerticalModel::FundoDesfocado => {
            let keep = 1.0 - f32::from(look.darken.min(100)) / 100.0 * 0.85;
            let cover = crop_area(src, w, h, 50);
            let small = blurred(src, cover, look.blur);
            scale_into(&mut out, w, h, (0, h), &small, Area::whole(&small), keep);
            band(&mut out, w, h, src, look);
        }
        VerticalModel::FundoDaMarca => {
            let keep = 1.0 - f32::from(look.darken.min(100)) / 100.0 * 0.85;
            match background {
                Some(bg) => {
                    let cover = crop_area(bg, w, h, 50);
                    scale_into(&mut out, w, h, (0, h), bg, cover, keep);
                }
                None => {
                    let [r, g, b] = look.background_color;
                    let px = [shade(r, keep), shade(g, keep), shade(b, keep), 255];
                    out.par_chunks_mut(4).for_each(|p| p.copy_from_slice(&px));
                }
            }
            band(&mut out, w, h, src, look);
        }
    }
    VideoFrame::new(w as u32, h as u32, out)
        .unwrap_or_else(|_| VideoFrame::black(w as u32, h as u32))
}

/// Amplia/reduz o quadro inteiro para `width`×`height` (prévia pequena).
pub fn scale(src: &VideoFrame, width: u32, height: u32) -> VideoFrame {
    let (w, h) = (width.max(2) as usize, height.max(2) as usize);
    let mut out = vec![0u8; w * h * 4];
    scale_into(&mut out, w, h, (0, h), src, Area::whole(src), 1.0);
    VideoFrame::new(w as u32, h as u32, out)
        .unwrap_or_else(|_| VideoFrame::black(w as u32, h as u32))
}

/// Faixa com o vídeo inteiro (largura toda), na posição escolhida.
fn band(out: &mut [u8], w: usize, h: usize, src: &VideoFrame, look: &VerticalSettings) {
    let bh =
        ((w as f32 * src.height() as f32 / src.width().max(1) as f32).round() as usize).clamp(1, h);
    let y0 = ((h - bh) as f32 * look.position.fraction()).round() as usize;
    scale_into(out, w, h, (y0, y0 + bh), src, Area::whole(src), 1.0);
}

/// Parte de `src` com a proporção `w`:`h` que cobre a tela, com o centro em
/// `center` (0 = à esquerda/em cima, 100 = à direita/embaixo).
fn crop_area(src: &VideoFrame, w: usize, h: usize, center: u8) -> Area {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    let target = w as f32 / h as f32;
    let t = f32::from(center.min(100)) / 100.0;
    if sw / sh > target {
        let cw = sh * target;
        Area {
            x: (sw - cw) * t,
            y: 0.0,
            w: cw,
            h: sh,
        }
    } else {
        let ch = sw / target;
        Area {
            x: 0.0,
            y: (sh - ch) * t,
            w: sw,
            h: ch,
        }
    }
}

#[inline]
fn shade(c: u8, keep: f32) -> u8 {
    (f32::from(c) * keep).round().clamp(0.0, 255.0) as u8
}

/// Versão pequena e borrada de `area` (média por blocos + duas passadas de
/// caixa 3×3): ampliada depois, vira um fundo desfocado suave.
fn blurred(src: &VideoFrame, area: Area, blur: u8) -> VideoFrame {
    let strength = f32::from(blur.min(100)) / 100.0;
    // Mais desfoque = imagem menor antes de ampliar.
    let th = (96.0 - 84.0 * strength).round().max(8.0) as usize;
    let tw = ((th as f32 * area.w / area.h.max(1.0)).round() as usize).max(4);
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let data = src.data();
    let mut small = vec![0u8; tw * th * 4];
    small
        .par_chunks_mut(tw * 4)
        .enumerate()
        .for_each(|(ty, row)| {
            let y0 = (area.y + area.h * ty as f32 / th as f32) as usize;
            let y1 = ((area.y + area.h * (ty + 1) as f32 / th as f32) as usize).clamp(y0 + 1, sh);
            // Amostra no máximo ~8×8 pontos por bloco (rápido e suficiente).
            let ystep = ((y1 - y0) / 8).max(1);
            for tx in 0..tw {
                let x0 = (area.x + area.w * tx as f32 / tw as f32) as usize;
                let x1 =
                    ((area.x + area.w * (tx + 1) as f32 / tw as f32) as usize).clamp(x0 + 1, sw);
                let xstep = ((x1 - x0) / 8).max(1);
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                let mut y = y0.min(sh - 1);
                while y < y1 {
                    let mut x = x0.min(sw - 1);
                    while x < x1 {
                        let i = (y * sw + x) * 4;
                        acc[0] += u32::from(data[i]);
                        acc[1] += u32::from(data[i + 1]);
                        acc[2] += u32::from(data[i + 2]);
                        n += 1;
                        x += xstep;
                    }
                    y += ystep;
                }
                let n = n.max(1);
                let o = tx * 4;
                row[o] = (acc[0] / n) as u8;
                row[o + 1] = (acc[1] / n) as u8;
                row[o + 2] = (acc[2] / n) as u8;
                row[o + 3] = 255;
            }
        });
    for _ in 0..2 {
        small = box3(&small, tw, th);
    }
    VideoFrame::new(tw as u32, th as u32, small)
        .unwrap_or_else(|_| VideoFrame::black(tw as u32, th as u32))
}

/// Caixa 3×3 (bordas repetidas).
fn box3(src: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            for dy in [-1i32, 0, 1] {
                let yy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in [-1i32, 0, 1] {
                    let xx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let i = (yy * w + xx) * 4;
                    acc[0] += u32::from(src[i]);
                    acc[1] += u32::from(src[i + 1]);
                    acc[2] += u32::from(src[i + 2]);
                }
            }
            let o = (y * w + x) * 4;
            out[o] = (acc[0] / 9) as u8;
            out[o + 1] = (acc[1] / 9) as u8;
            out[o + 2] = (acc[2] / 9) as u8;
            out[o + 3] = 255;
        }
    }
    out
}

/// Amplia/reduz a parte `area` de `src` (bilinear) para as linhas `rows`
/// (`(início, fim)`) de `out` (`w` de largura), multiplicando a cor por `keep`.
fn scale_into(
    out: &mut [u8],
    w: usize,
    h: usize,
    rows: (usize, usize),
    src: &VideoFrame,
    area: Area,
    keep: f32,
) {
    let (y_start, y_end) = (rows.0.min(h), rows.1.min(h));
    if y_end <= y_start || area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    if sw == 0 || sh == 0 {
        return;
    }
    let data = src.data();
    let band_h = (y_end - y_start) as f32;
    // Colunas: índice da esquerda e peso (0–256) do vizinho à direita.
    let cols: Vec<(usize, usize, u32)> = (0..w)
        .map(|x| {
            let sx =
                (area.x + (x as f32 + 0.5) * area.w / w as f32 - 0.5).clamp(0.0, sw as f32 - 1.0);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            (x0, x1, ((sx - x0 as f32) * 256.0) as u32)
        })
        .collect();
    let keep = (keep.clamp(0.0, 1.0) * 256.0).round() as u32;
    out[y_start * w * 4..y_end * w * 4]
        .par_chunks_mut(w * 4)
        .enumerate()
        .for_each(|(i, row)| {
            let sy =
                (area.y + (i as f32 + 0.5) * area.h / band_h - 0.5).clamp(0.0, sh as f32 - 1.0);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min(sh - 1);
            let fy = ((sy - y0 as f32) * 256.0) as u32;
            let r0 = &data[y0 * sw * 4..(y0 + 1) * sw * 4];
            let r1 = &data[y1 * sw * 4..(y1 + 1) * sw * 4];
            for (px, &(x0, x1, fx)) in row.chunks_exact_mut(4).zip(&cols) {
                let (a, b) = (x0 * 4, x1 * 4);
                for c in 0..3 {
                    let top = u32::from(r0[a + c]) * (256 - fx) + u32::from(r0[b + c]) * fx;
                    let bot = u32::from(r1[a + c]) * (256 - fx) + u32::from(r1[b + c]) * fx;
                    let v = (top * (256 - fy) + bot * fy) >> 16;
                    px[c] = ((v * keep) >> 8) as u8;
                }
                px[3] = 255;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::vertical::VerticalPosition;

    /// Quadro 16:9 com a metade esquerda vermelha e a direita azul.
    fn halves() -> VideoFrame {
        let (w, h) = (64u32, 36u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..h {
            for x in 0..w {
                data.extend_from_slice(if x < w / 2 {
                    &[255, 0, 0, 255]
                } else {
                    &[0, 0, 255, 255]
                });
            }
        }
        VideoFrame::new(w, h, data).expect("quadro")
    }

    fn look(model: VerticalModel) -> VerticalSettings {
        VerticalSettings {
            model,
            ..VerticalSettings::default()
        }
    }

    fn px(f: &VideoFrame, x: u32, y: u32) -> [u8; 4] {
        f.pixel(x, y).expect("pixel")
    }

    #[test]
    fn crop_follows_the_chosen_side() {
        let src = halves();
        let mut l = look(VerticalModel::Recorte);
        l.crop_center = 0;
        let out = render(&src, 90, 160, &l, None);
        assert_eq!((out.width(), out.height()), (90, 160));
        assert_eq!(px(&out, 45, 80), [255, 0, 0, 255], "encostado à esquerda");
        l.crop_center = 100;
        let out = render(&src, 90, 160, &l, None);
        assert_eq!(px(&out, 45, 80), [0, 0, 255, 255], "encostado à direita");
    }

    #[test]
    fn blurred_background_keeps_the_whole_picture_in_a_band() {
        let src = halves();
        let mut l = look(VerticalModel::FundoDesfocado);
        l.darken = 0;
        let out = render(&src, 90, 160, &l, None);
        // Faixa no meio: 90 × 51 px, das linhas ~55 a ~105; as duas metades aparecem.
        assert_eq!(px(&out, 10, 80), [255, 0, 0, 255]);
        assert_eq!(px(&out, 80, 80), [0, 0, 255, 255]);
        // Fundo: o meio do vídeo borrado (mistura de vermelho e azul).
        let bg = px(&out, 45, 5);
        assert!(bg[0] > 40 && bg[2] > 40, "{bg:?}");
        // Escurecer deixa o fundo mais escuro, e a faixa igual.
        l.darken = 100;
        let dark = render(&src, 90, 160, &l, None);
        let d = px(&dark, 45, 5);
        assert!(u32::from(d[0]) + u32::from(d[2]) < u32::from(bg[0]) + u32::from(bg[2]));
        assert_eq!(px(&dark, 10, 80), [255, 0, 0, 255]);
    }

    #[test]
    fn band_position_and_brand_background() {
        let src = halves();
        let mut l = look(VerticalModel::FundoDaMarca);
        l.darken = 0;
        l.background_color = [0, 255, 0];
        l.position = VerticalPosition::EmCima;
        let out = render(&src, 90, 160, &l, None);
        assert_eq!(px(&out, 45, 2), [0, 255, 0, 255], "cor da marca em cima");
        assert_eq!(px(&out, 10, 40), [255, 0, 0, 255], "faixa mais para cima");
        assert_eq!(px(&out, 45, 150), [0, 255, 0, 255]);
        // Com arte: a imagem cobre a tela.
        let art = VideoFrame::solid(1080, 1920, [10, 20, 30, 255]);
        let out = render(&src, 90, 160, &l, Some(&art));
        assert_eq!(px(&out, 45, 150), [10, 20, 30, 255]);
    }

    #[test]
    fn scale_fills_everything() {
        let out = scale(&halves(), 90, 160);
        assert_eq!(px(&out, 5, 0), [255, 0, 0, 255]);
        assert_eq!(px(&out, 85, 159), [0, 0, 255, 255]);
    }

    /// Tempo de um quadro 1080×1920 a partir de 1080p (rodar com
    /// `cargo test --release -p sintonia-mixer vertical_speed -- --ignored --nocapture`).
    #[test]
    #[ignore = "medição de desempenho"]
    fn vertical_speed() {
        let src = VideoFrame::solid(1920, 1080, [90, 120, 200, 255]);
        for model in VerticalModel::ALL {
            let l = look(model);
            let start = std::time::Instant::now();
            for _ in 0..30 {
                std::hint::black_box(render(&src, 1080, 1920, &l, None));
            }
            println!(
                "{model:?}: {:.1} ms/quadro",
                start.elapsed().as_secs_f64() * 1000.0 / 30.0
            );
        }
    }
}
