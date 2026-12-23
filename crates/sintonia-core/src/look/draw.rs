//! O desenho dos ajustes de imagem de uma entrada — cor, chroma/luma key e
//! posição (zoom, mover, girar, recortar, espelhar) — sobre quadros RGBA8,
//! numa passada só e em paralelo por linha.
//!
//! É a referência: o processador desenha com [`apply`]; a placa de vídeo
//! (`sintonia-gpu`, `look.wgsl`) faz a mesma conta com os números de
//! [`LookPlan`], na mesma ordem.
//!
//! Ordem: posição (de onde vem cada pixel) → key (na cor original) → cor →
//! alfa. Onde fica transparente, o RGB vira preto: no Output sozinho aparece
//! preto, numa camada de overlay aparece o que está embaixo.

use rayon::prelude::*;

use super::{ColourAdjust, InputLook, KeyMode, KeySettings, Position};
use crate::frame::VideoFrame;

/// Aplica `look` a `src` (devolve uma cópia; `src` não muda).
pub fn apply(src: &VideoFrame, look: &InputLook) -> VideoFrame {
    let (w, h) = (src.width() as usize, src.height() as usize);
    if look.is_neutral() || w == 0 || h == 0 {
        return src.clone();
    }
    let plan = LookPlan::new(look, w, h);
    let data = src.data();
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            px.copy_from_slice(&plan.pixel(data, x, y));
        }
    });
    VideoFrame::new(w as u32, h as u32, out).unwrap_or_else(|_| src.clone())
}

/// As contas de um ajuste para um quadro `w`×`h`, prontas (tabelas da cor,
/// direção da cor-chave, rotação…): o processador usa em [`apply`] e a placa
/// recebe os mesmos números.
#[derive(Debug, Clone, PartialEq)]
pub struct LookPlan {
    pub colour: ColourLut,
    pub keyer: Keyer,
    pub geometry: Geometry,
    /// 0 a 1.
    pub opacity: f32,
}

impl LookPlan {
    pub fn new(look: &InputLook, w: usize, h: usize) -> Self {
        Self {
            colour: ColourLut::new(&look.colour),
            keyer: Keyer::new(&look.key),
            geometry: Geometry::new(&look.position, w, h),
            opacity: look.colour.opacity.clamp(0.0, 1.0),
        }
    }

    /// O pixel (`x`, `y`) ajustado, lendo de `data` (RGBA `w`×`h`).
    #[inline]
    pub fn pixel(&self, data: &[u8], x: usize, y: usize) -> [u8; 4] {
        let Some(raw) = self.geometry.sample(data, x, y) else {
            return [0; 4]; // fora da imagem: transparente
        };
        let (rgb, key_alpha) = self.keyer.key(raw);
        let a = f32::from(raw[3]) / 255.0 * key_alpha * self.opacity;
        let a8 = (a * 255.0 + 0.5) as u8;
        if a8 == 0 {
            return [0; 4];
        }
        let rgb = self.colour.apply(rgb);
        [rgb[0], rgb[1], rgb[2], a8]
    }
}

// ------------------------------------------------------------------ cor

/// Brilho, contraste, gama e ganho por canal viram 3 tabelas de 256 valores;
/// a saturação mistura os canais depois.
#[derive(Debug, Clone, PartialEq)]
pub struct ColourLut {
    /// Uma tabela por canal (R, G, B): valor de entrada → de saída.
    pub lut: [[u8; 256]; 3],
    pub saturation: f32,
    /// Nada a fazer na cor (só a opacidade pode ter mudado).
    pub identity: bool,
}

impl ColourLut {
    pub fn new(c: &ColourAdjust) -> Self {
        let c = c.clamped();
        let gains = [c.red, c.green, c.blue];
        let mut lut = [[0u8; 256]; 3];
        for (ch, table) in lut.iter_mut().enumerate() {
            for (v, out) in table.iter_mut().enumerate() {
                let mut x = v as f32 / 255.0;
                if c.gamma != 1.0 {
                    x = x.powf(1.0 / c.gamma);
                }
                x = (x - 0.5) * c.contrast + 0.5 + c.brightness;
                x *= gains[ch];
                *out = (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
        let mut neutral = c;
        neutral.opacity = 1.0;
        Self {
            lut,
            saturation: c.saturation,
            identity: neutral.is_neutral(),
        }
    }

    #[inline]
    pub fn apply(&self, rgb: [u8; 3]) -> [u8; 3] {
        if self.identity {
            return rgb;
        }
        let mut out = [
            self.lut[0][usize::from(rgb[0])],
            self.lut[1][usize::from(rgb[1])],
            self.lut[2][usize::from(rgb[2])],
        ];
        if self.saturation != 1.0 {
            let f = out.map(f32::from);
            let y = 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2];
            for (o, v) in out.iter_mut().zip(f) {
                *o = (y + (v - y) * self.saturation).clamp(0.0, 255.0).round() as u8;
            }
        }
        out
    }
}

// ------------------------------------------------------------------ key

/// Y, Cb, Cr (BT.709) com RGB em 0–255 → Y em 0–1 e Cb/Cr em −0,5–0,5.
#[inline]
pub fn ycbcr(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (y, (b - y) / 1.8556, (r - y) / 1.5748)
}

#[inline]
fn rgb_from(y: f32, cb: f32, cr: f32) -> [u8; 3] {
    let r = y + 1.5748 * cr;
    let b = y + 1.8556 * cb;
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    [r, g, b].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

#[inline]
fn smoothstep(lo: f32, hi: f32, x: f32) -> f32 {
    if hi <= lo {
        return if x >= hi { 1.0 } else { 0.0 };
    }
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// O recorte por cor ou brilho, já com as contas prontas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keyer {
    Off,
    Chroma {
        /// Direção (unitária) da cor-chave no plano Cb/Cr e o tamanho dela.
        dir: (f32, f32),
        mag: f32,
        /// "Quanto de cor-chave": opaco abaixo de `lo`, transparente acima de `hi`.
        lo: f32,
        hi: f32,
        spill: f32,
    },
    Luma {
        lo: f32,
        hi: f32,
    },
}

impl Keyer {
    pub fn new(k: &KeySettings) -> Self {
        let k = k.clamped();
        match k.mode {
            KeyMode::Desligado => Self::Off,
            KeyMode::Luma => Self::Luma {
                lo: k.luma_threshold,
                hi: k.luma_threshold + k.luma_softness.max(0.002),
            },
            KeyMode::Chroma => {
                let (_, cb, cr) = ycbcr(k.color[0], k.color[1], k.color[2]);
                let mag = (cb * cb + cr * cr).sqrt();
                if mag < 0.03 {
                    // Cinza não serve de cor-chave.
                    return Self::Off;
                }
                let hi = 1.0 - k.tolerance;
                Self::Chroma {
                    dir: (cb / mag, cr / mag),
                    mag,
                    lo: hi - k.softness.max(0.002),
                    hi,
                    spill: k.spill,
                }
            }
        }
    }

    /// Cor (com o reflexo tirado) e o alfa do key (1 = fica, 0 = some).
    #[inline]
    pub fn key(&self, p: [u8; 4]) -> ([u8; 3], f32) {
        let rgb = [p[0], p[1], p[2]];
        match *self {
            Self::Off => (rgb, 1.0),
            Self::Luma { lo, hi } => {
                let (y, _, _) = ycbcr(p[0], p[1], p[2]);
                (rgb, smoothstep(lo, hi, y))
            }
            Self::Chroma {
                dir,
                mag,
                lo,
                hi,
                spill,
            } => {
                let (y, cb, cr) = ycbcr(p[0], p[1], p[2]);
                let proj = cb * dir.0 + cr * dir.1;
                let (pb, pr) = (cb - proj * dir.0, cr - proj * dir.1);
                let perp = (pb * pb + pr * pr).sqrt();
                let amount = (proj - 2.0 * perp) / mag;
                let alpha = 1.0 - smoothstep(lo, hi, amount);
                if proj > 0.0 && spill > 0.0 && alpha > 0.0 {
                    let cut = proj * spill;
                    (rgb_from(y, cb - cut * dir.0, cr - cut * dir.1), alpha)
                } else {
                    (rgb, alpha)
                }
            }
        }
    }
}

// ------------------------------------------------------------------ posição

/// De onde vem cada pixel de saída (mapeamento inverso).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub w: usize,
    pub h: usize,
    /// Recorte em pixels da imagem de origem: [x0, x1) × [y0, y1).
    pub crop: (f32, f32, f32, f32),
    pub mirror: bool,
    /// Sem zoom/mover/girar: cópia direta.
    pub identity: bool,
    pub center: (f32, f32),
    pub sin: f32,
    pub cos: f32,
    pub inv_zoom: f32,
}

impl Geometry {
    pub fn new(p: &Position, w: usize, h: usize) -> Self {
        let p = p.clamped();
        let (wf, hf) = (w as f32, h as f32);
        let (sin, cos) = p.rotate.to_radians().sin_cos();
        Self {
            w,
            h,
            crop: (
                p.crop[0] * wf,
                wf - p.crop[1] * wf,
                p.crop[2] * hf,
                hf - p.crop[3] * hf,
            ),
            mirror: p.mirror,
            identity: p.is_identity_geometry(),
            center: (wf * (0.5 + p.pan_x), hf * (0.5 + p.pan_y)),
            sin,
            cos,
            inv_zoom: 1.0 / p.zoom,
        }
    }

    #[inline]
    pub fn sample(&self, data: &[u8], x: usize, y: usize) -> Option<[u8; 4]> {
        let (wf, hf) = (self.w as f32, self.h as f32);
        if self.identity {
            let sx = if self.mirror { self.w - 1 - x } else { x };
            let (cx, cy) = (sx as f32 + 0.5, y as f32 + 0.5);
            if cx < self.crop.0 || cx > self.crop.1 || cy < self.crop.2 || cy > self.crop.3 {
                return None;
            }
            let i = (y * self.w + sx) * 4;
            return data.get(i..i + 4).map(|p| [p[0], p[1], p[2], p[3]]);
        }
        let dx = x as f32 + 0.5 - self.center.0;
        let dy = y as f32 + 0.5 - self.center.1;
        let mut sx = (self.cos * dx + self.sin * dy) * self.inv_zoom + wf * 0.5;
        let sy = (-self.sin * dx + self.cos * dy) * self.inv_zoom + hf * 0.5;
        if self.mirror {
            sx = wf - sx;
        }
        if sx < self.crop.0 || sx > self.crop.1 || sy < self.crop.2 || sy > self.crop.3 {
            return None;
        }
        Some(bilinear(data, self.w, self.h, sx - 0.5, sy - 0.5))
    }
}

#[inline]
fn bilinear(data: &[u8], w: usize, h: usize, x: f32, y: f32) -> [u8; 4] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let px = |xx: usize, yy: usize| {
        let i = (yy * w + xx) * 4;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    };
    let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
    let mut out = [0u8; 4];
    for k in 0..4 {
        let top = f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * fx;
        let bottom = f32::from(c[k]) + (f32::from(d[k]) - f32::from(c[k])) * fx;
        out[k] = (top + (bottom - top) * fy + 0.5) as u8;
    }
    out
}
