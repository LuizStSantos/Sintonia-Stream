//! Saída vertical 9:16: transforma o quadro deitado do Output num quadro em
//! pé, nos modelos Recorte, Fundo desfocado e Fundo da marca.
//!
//! As contas ficam num [`Plan`] (de onde vem cada coluna e cada linha, os
//! blocos do desfoque, quanto o fundo escurece): o processador ([`draw`]) e a
//! placa de vídeo (crate `sintonia-gpu`, com o mixer na placa) desenham do
//! mesmo plano, em inteiros, e dão o mesmo resultado ponto a ponto.
//!
//! Funções puras sobre quadros RGBA8 (paralelizadas por linha com `rayon`). A
//! engine chama numa thread própria — nunca na thread do mixer.

use std::sync::Arc;

use rayon::prelude::*;
use sintonia_core::vertical::{VerticalModel, VerticalSettings};
use sintonia_core::{VideoFrame, YuvFormat, YuvFrame};

/// Retângulo em pixels (pode ser fracionário na origem).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn whole((w, h): (u32, u32)) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        }
    }
}

/// Uma ampliação/redução bilinear, em inteiros: de onde vem cada coluna e
/// cada linha da saída.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scale {
    /// Por coluna da saída: coluna da esquerda, a da direita e o peso da
    /// direita (0–255).
    pub cols: Vec<[u32; 3]>,
    /// Por linha desenhada: linha de cima, a de baixo e o peso da de baixo.
    pub rows: Vec<[u32; 3]>,
    /// Quanto da cor fica (0–256; 256 = igual).
    pub keep: u32,
}

/// O fundo desfocado começa numa versão pequena do quadro: cada ponto é a
/// média de um bloco (no máximo ~8×8 amostras), depois duas caixas 3×3.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blur {
    pub width: u32,
    pub height: u32,
    /// Por coluna da versão pequena: primeira coluna, fim (sem ela) e passo.
    pub cols: Vec<[u32; 3]>,
    /// Por linha: primeira linha, fim (sem ela) e passo.
    pub rows: Vec<[u32; 3]>,
}

/// O que fica atrás da faixa (no Recorte, a tela toda).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backdrop {
    /// Recorte: uma parte do quadro cobrindo a tela.
    Crop(Scale),
    /// O próprio quadro pequeno e borrado ([`Blur`]), ampliado.
    Blurred(Blur, Scale),
    /// A arte da marca cobrindo a tela.
    Art(Scale),
    /// Cor da marca (já escurecida).
    Color([u8; 3]),
}

/// Como desenhar a vertical de um quadro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub width: u32,
    pub height: u32,
    pub backdrop: Backdrop,
    /// A faixa com o quadro inteiro: a primeira linha dela e a escala.
    pub band: Option<(u32, Scale)>,
}

/// O plano da vertical `width`×`height` de um quadro `src` (largura, altura)
/// segundo `look`. `art` é o tamanho da arte do "Fundo da marca" (sem arte,
/// a cor de `look`).
pub fn plan(
    src: (u32, u32),
    width: u32,
    height: u32,
    look: &VerticalSettings,
    art: Option<(u32, u32)>,
) -> Plan {
    let (w, h) = (width.max(2), height.max(2));
    let keep = 1.0 - f32::from(look.darken.min(100)) / 100.0 * 0.85;
    let backdrop = match look.model {
        VerticalModel::Recorte => Backdrop::Crop(scale_plan(
            src,
            crop_area(src, w, h, look.crop_center),
            w,
            h,
            1.0,
        )),
        VerticalModel::FundoDesfocado => {
            let blur = blur_plan(src, crop_area(src, w, h, 50), look.blur);
            let small = (blur.width, blur.height);
            let scale = scale_plan(small, Area::whole(small), w, h, keep);
            Backdrop::Blurred(blur, scale)
        }
        VerticalModel::FundoDaMarca => match art {
            Some(size) => Backdrop::Art(scale_plan(size, crop_area(size, w, h, 50), w, h, keep)),
            None => Backdrop::Color(look.background_color.map(|c| shade(c, keep))),
        },
    };
    let band = (look.model != VerticalModel::Recorte).then(|| {
        // Faixa com o vídeo inteiro (largura toda), na posição escolhida.
        let bh = ((w as f32 * src.1 as f32 / src.0.max(1) as f32).round() as u32).clamp(1, h);
        let y0 = ((h - bh) as f32 * look.position.fraction()).round() as u32;
        (y0, scale_plan(src, Area::whole(src), w, bh, 1.0))
    });
    Plan {
        width: w,
        height: h,
        backdrop,
        band,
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
    let plan = plan(
        (src.width(), src.height()),
        width,
        height,
        look,
        background.map(|b| (b.width(), b.height())),
    );
    draw(&plan, src, background)
}

/// Desenha `plan` no processador: `src` é o quadro deitado e `art`, a arte
/// do "Fundo da marca" (se o plano usa uma).
pub fn draw(plan: &Plan, src: &VideoFrame, art: Option<&VideoFrame>) -> VideoFrame {
    let (w, h) = (plan.width as usize, plan.height as usize);
    let mut out = vec![0u8; w * h * 4];
    match &plan.backdrop {
        Backdrop::Crop(scale) => scale_rows(&mut out, w, 0, src, scale),
        Backdrop::Blurred(blur, scale) => {
            let small = blurred(src, blur);
            scale_rows(&mut out, w, 0, &small, scale);
        }
        Backdrop::Art(scale) => {
            if let Some(art) = art {
                scale_rows(&mut out, w, 0, art, scale);
            }
        }
        Backdrop::Color([r, g, b]) => {
            let px = [*r, *g, *b, 255];
            out.par_chunks_mut(4).for_each(|p| p.copy_from_slice(&px));
        }
    }
    if let Some((y0, scale)) = &plan.band {
        scale_rows(&mut out, w, *y0 as usize, src, scale);
    }
    VideoFrame::new(w as u32, h as u32, out)
        .unwrap_or_else(|_| VideoFrame::black(w as u32, h as u32))
}

/// Amplia/reduz o quadro inteiro para `width`×`height` (prévia pequena).
pub fn scale(src: &VideoFrame, width: u32, height: u32) -> VideoFrame {
    let (w, h) = (width.max(2), height.max(2));
    let size = (src.width(), src.height());
    let mut out = vec![0u8; w as usize * h as usize * 4];
    scale_rows(
        &mut out,
        w as usize,
        0,
        src,
        &scale_plan(size, Area::whole(size), w, h, 1.0),
    );
    VideoFrame::new(w, h, out).unwrap_or_else(|_| VideoFrame::black(w, h))
}

/// O pedido da vertical para a placa de vídeo: com o mixer na placa, a saída
/// vertical da engine pede isto ([`crate::ProgramSink::vertical`]) e recebe a
/// vertical já desenhada ([`VerticalFrame`]), sem o Program voltar para a
/// memória nem o processador desenhar.
#[derive(Debug, Clone)]
pub struct VerticalJob {
    /// Tamanho da vertical (ex.: 1080×1920).
    pub width: u32,
    pub height: u32,
    pub look: VerticalSettings,
    /// A arte do "Fundo da marca", já decodificada.
    pub art: Option<Arc<VideoFrame>>,
    /// Formatos YUV das saídas verticais (NV12 nos encoders).
    pub yuv: Vec<YuvFormat>,
    /// A vertical inteira em RGBA (tela cheia da vertical, saída sem YUV).
    pub rgba: bool,
    /// Prévia pequena para a tela (largura, altura).
    pub preview: Option<(u32, u32)>,
}

impl VerticalJob {
    /// O plano da vertical `width`×`height` de um quadro `src`.
    pub fn plan(&self, src: (u32, u32), width: u32, height: u32) -> Plan {
        let art = self.art.as_ref().map(|a| (a.width(), a.height()));
        plan(src, width, height, &self.look, art)
    }
}

/// A vertical desenhada pela placa, nos formatos que o [`VerticalJob`] pediu.
#[derive(Debug, Clone, Default)]
pub struct VerticalFrame {
    /// Inteira em RGBA (se pedida).
    pub rgba: Option<Arc<VideoFrame>>,
    /// Inteira em cada formato YUV pedido.
    pub yuv: Vec<Arc<YuvFrame>>,
    /// A prévia pequena (se pedida).
    pub preview: Option<Arc<VideoFrame>>,
}

impl VerticalFrame {
    /// A vertical no formato `format`, se a placa converteu.
    pub fn yuv(&self, format: YuvFormat) -> Option<&Arc<YuvFrame>> {
        self.yuv.iter().find(|f| f.format() == format)
    }
}

/// Parte de `src` com a proporção `w`:`h` que cobre a tela, com o centro em
/// `center` (0 = à esquerda/em cima, 100 = à direita/embaixo).
fn crop_area((sw, sh): (u32, u32), w: u32, h: u32, center: u8) -> Area {
    let (sw, sh) = (sw as f32, sh as f32);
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

/// A escala da parte `area` de um quadro `src` para `w` colunas e `rows`
/// linhas, multiplicando a cor por `keep`. Vazia se não há o que desenhar.
fn scale_plan((sw, sh): (u32, u32), area: Area, w: u32, rows: u32, keep: f32) -> Scale {
    let keep = (keep.clamp(0.0, 1.0) * 256.0).round() as u32;
    if rows == 0 || w == 0 || area.w <= 0.0 || area.h <= 0.0 || sw == 0 || sh == 0 {
        return Scale {
            keep,
            ..Scale::default()
        };
    }
    // Ponto de origem de cada ponto de saída: índice e peso (0–256) do vizinho.
    let line = |n: u32, start: f32, len: f32, size: u32| -> Vec<[u32; 3]> {
        (0..n)
            .map(|i| {
                let s =
                    (start + (i as f32 + 0.5) * len / n as f32 - 0.5).clamp(0.0, size as f32 - 1.0);
                let a = s.floor() as u32;
                let b = (a + 1).min(size - 1);
                [a, b, ((s - a as f32) * 256.0) as u32]
            })
            .collect()
    };
    Scale {
        cols: line(w, area.x, area.w, sw),
        rows: line(rows, area.y, area.h, sh),
        keep,
    }
}

/// Os blocos da versão pequena de `area` (mais desfoque = menor).
fn blur_plan((sw, sh): (u32, u32), area: Area, blur: u8) -> Blur {
    let strength = f32::from(blur.min(100)) / 100.0;
    let th = (96.0 - 84.0 * strength).round().max(8.0) as u32;
    let tw = ((th as f32 * area.w / area.h.max(1.0)).round() as u32).max(4);
    let (sw, sh) = (sw.max(1), sh.max(1));
    // Cada bloco: começo (dentro do quadro), fim e passo de no máximo ~8
    // amostras (rápido e suficiente).
    let blocks = |n: u32, start: f32, len: f32, size: u32| -> Vec<[u32; 3]> {
        (0..n)
            .map(|i| {
                let a = (start + len * i as f32 / n as f32) as u32;
                let b = ((start + len * (i + 1) as f32 / n as f32) as u32)
                    .clamp(a + 1, size.max(a + 1));
                [a.min(size - 1), b, ((b - a) / 8).max(1)]
            })
            .collect()
    };
    Blur {
        width: tw,
        height: th,
        cols: blocks(tw, area.x, area.w, sw),
        rows: blocks(th, area.y, area.h, sh),
    }
}

/// A versão pequena e borrada de `src` (média por blocos + duas passadas de
/// caixa 3×3): ampliada depois, vira um fundo desfocado suave.
fn blurred(src: &VideoFrame, blur: &Blur) -> VideoFrame {
    let (tw, th) = (blur.width as usize, blur.height as usize);
    let sw = src.width() as usize;
    let data = src.data();
    let mut small = vec![0u8; tw * th * 4];
    small
        .par_chunks_mut(tw * 4)
        .zip(&blur.rows)
        .for_each(|(row, &[y0, y1, ystep])| {
            for (px, &[x0, x1, xstep]) in row.chunks_exact_mut(4).zip(&blur.cols) {
                let mut acc = [0u32; 3];
                let mut n = 0u32;
                let mut y = y0;
                while y < y1 {
                    let mut x = x0;
                    while x < x1 {
                        let i = (y as usize * sw + x as usize) * 4;
                        if let Some(p) = data.get(i..i + 3) {
                            acc[0] += u32::from(p[0]);
                            acc[1] += u32::from(p[1]);
                            acc[2] += u32::from(p[2]);
                        }
                        n += 1;
                        x += xstep;
                    }
                    y += ystep;
                }
                let n = n.max(1);
                px.copy_from_slice(&[
                    (acc[0] / n) as u8,
                    (acc[1] / n) as u8,
                    (acc[2] / n) as u8,
                    255,
                ]);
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

/// Desenha `src` com `scale` nas linhas de `out` (`w` de largura) a partir
/// de `y_start` (uma linha por linha da escala).
fn scale_rows(out: &mut [u8], w: usize, y_start: usize, src: &VideoFrame, scale: &Scale) {
    let sw = src.width() as usize;
    let data = src.data();
    let start = y_start * w * 4;
    let end = (start + scale.rows.len() * w * 4).min(out.len());
    let Some(band) = out.get_mut(start..end) else {
        return;
    };
    let keep = scale.keep;
    band.par_chunks_mut(w * 4)
        .zip(&scale.rows)
        .for_each(|(row, &[y0, y1, fy])| {
            let line = |y: u32| data.get(y as usize * sw * 4..(y as usize + 1) * sw * 4);
            let (Some(r0), Some(r1)) = (line(y0), line(y1)) else {
                return;
            };
            for (px, &[x0, x1, fx]) in row.chunks_exact_mut(4).zip(&scale.cols) {
                let (a, b) = (x0 as usize * 4, x1 as usize * 4);
                let (Some(t0), Some(t1), Some(b0), Some(b1)) = (
                    r0.get(a..a + 3),
                    r0.get(b..b + 3),
                    r1.get(a..a + 3),
                    r1.get(b..b + 3),
                ) else {
                    continue;
                };
                for c in 0..3 {
                    let top = u32::from(t0[c]) * (256 - fx) + u32::from(t1[c]) * fx;
                    let bot = u32::from(b0[c]) * (256 - fx) + u32::from(b1[c]) * fx;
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
