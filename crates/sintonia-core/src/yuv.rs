//! Quadros YUV prontos para as saídas.
//!
//! A placa de vídeo entrega o Program já no formato de cada saída (ADR 0006,
//! fase 3): **NV12** (4:2:0) para os encoders, **UYVY** (4:2:2, 8 bits) para
//! NDI e SDI e **v210** (4:2:2, 10 bits) para o SDI de 10 bits. Assim a saída
//! não converte RGBA no processador. [`YuvFrame::from_rgba`] é a conta de
//! referência, em inteiros: a placa faz exatamente a mesma (os testes comparam
//! byte a byte).
//!
//! Faixa limitada (8 bits: Y 16–235, U/V 16–240; 10 bits: o mesmo ×4). A cor
//! de cada bloco é a média dos pixels dele (2×2 no NV12, 2×1 no 4:2:2); nas
//! bordas de tamanho ímpar, o pixel da borda conta de novo.

use std::fmt;

use crate::error::{CoreError, CoreResult};
use crate::frame::VideoFrame;

/// Matriz de cor RGB → YUV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvMatrix {
    /// SD (até 576 linhas).
    Bt601,
    /// HD.
    Bt709,
    /// UHD (a placa Blackmagic pede em 4K e 8K).
    Bt2020,
}

impl YuvMatrix {
    /// A matriz das saídas com encoder: BT.709 em HD e acima (o 4K também: o
    /// vídeo é SDR), BT.601 em SD.
    pub fn for_height(height: u32) -> Self {
        if height > 576 {
            Self::Bt709
        } else {
            Self::Bt601
        }
    }

    /// A que o GStreamer usa por padrão em YUV de `height` linhas (e a que a
    /// placa Blackmagic pede para cada formato): BT.601 em SD, BT.709 em HD e
    /// BT.2020 a partir de 2160 linhas.
    pub fn gstreamer_default(height: u32) -> Self {
        if height >= 2160 {
            Self::Bt2020
        } else {
            Self::for_height(height)
        }
    }

    /// Nome da colorimetria nos caps do GStreamer.
    pub fn colorimetry(self) -> &'static str {
        match self {
            Self::Bt601 => "bt601",
            Self::Bt709 => "bt709",
            Self::Bt2020 => "bt2020",
        }
    }

    /// Pesos do vermelho e do azul no Y (Kr, Kb).
    pub fn kr_kb(self) -> (f64, f64) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }

    /// Coeficientes em ponto fixo (×65536), linhas Y, U e V (R, G, B).
    /// Cada linha soma o valor exato: branco vira Y 235 e cinza, U/V 128.
    pub fn coefficients(self) -> [i32; 9] {
        let (kr, kb) = self.kr_kb();
        let kg = 1.0 - kr - kb;
        let one = 65536.0_f64;
        let sy = 219.0 / 255.0 * one;
        let sc = 224.0 / 255.0 * one;
        let fix = |v: f64| v.round() as i32;
        let yr = fix(kr * sy);
        let yb = fix(kb * sy);
        let yg = fix(sy) - yr - yb;
        let ur = fix(-kr / (2.0 * (1.0 - kb)) * sc);
        let ug = fix(-kg / (2.0 * (1.0 - kb)) * sc);
        let ub = -(ur + ug);
        let vg = fix(-kg / (2.0 * (1.0 - kr)) * sc);
        let vb = fix(-kb / (2.0 * (1.0 - kr)) * sc);
        let vr = -(vg + vb);
        [yr, yg, yb, ur, ug, ub, vr, vg, vb]
    }
}

/// Arranjo dos bytes do quadro (o `format` nos caps do GStreamer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvLayout {
    /// 4:2:0, plano Y e depois U/V intercalados (encoders).
    Nv12,
    /// 4:2:2 em 8 bits, U Y V Y (NDI, SDI).
    Uyvy,
    /// 4:2:2 em 10 bits, 6 pixels em 16 bytes (SDI de 10 bits).
    V210,
}

/// Um plano do quadro no arranjo padrão do GStreamer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YuvPlane {
    /// Onde começa no quadro.
    pub offset: usize,
    /// Bytes por linha (com o enchimento).
    pub stride: usize,
    /// Bytes que valem em cada linha.
    pub row_bytes: usize,
    /// Linhas.
    pub rows: usize,
}

impl YuvLayout {
    /// Nome nos caps do GStreamer.
    pub fn gst_format(self) -> &'static str {
        match self {
            Self::Nv12 => "NV12",
            Self::Uyvy => "UYVY",
            Self::V210 => "v210",
        }
    }

    /// Bits de cada amostra.
    pub fn bits(self) -> u32 {
        match self {
            Self::V210 => 10,
            Self::Nv12 | Self::Uyvy => 8,
        }
    }

    /// Os planos de um quadro `width`×`height`.
    pub fn planes(self, width: u32, height: u32) -> Vec<YuvPlane> {
        let (w, h) = (width as usize, height as usize);
        match self {
            Self::Nv12 => {
                let stride = w.next_multiple_of(4);
                vec![
                    YuvPlane {
                        offset: 0,
                        stride,
                        row_bytes: w,
                        rows: h,
                    },
                    YuvPlane {
                        offset: stride * h.next_multiple_of(2),
                        stride,
                        row_bytes: 2 * w.div_ceil(2),
                        rows: h.div_ceil(2),
                    },
                ]
            }
            Self::Uyvy => {
                let stride = 4 * w.div_ceil(2);
                vec![YuvPlane {
                    offset: 0,
                    stride,
                    row_bytes: stride,
                    rows: h,
                }]
            }
            Self::V210 => {
                // Blocos de 48 pixels (8 grupos de 6) em 128 bytes.
                let stride = w.div_ceil(48) * 128;
                vec![YuvPlane {
                    offset: 0,
                    stride,
                    row_bytes: stride,
                    rows: h,
                }]
            }
        }
    }

    /// Tamanho do quadro em bytes.
    pub fn byte_len(self, width: u32, height: u32) -> usize {
        match self {
            Self::Nv12 => {
                let stride = (width as usize).next_multiple_of(4);
                stride * (height as usize).next_multiple_of(2)
                    + stride * (height as usize).div_ceil(2)
            }
            Self::Uyvy | Self::V210 => self
                .planes(width, height)
                .first()
                .map_or(0, |p| p.stride * p.rows),
        }
    }
}

/// O que uma saída quer: o arranjo e a matriz de cor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct YuvFormat {
    pub layout: YuvLayout,
    pub matrix: YuvMatrix,
}

impl YuvFormat {
    pub fn new(layout: YuvLayout, matrix: YuvMatrix) -> Self {
        Self { layout, matrix }
    }
}

/// Arredonda `acc` (coeficientes × cores somadas de `2^k` pixels) para um
/// nível de `bits` bits, a partir de `base` (16 no Y, 128 no U/V, em 8 bits).
fn level(acc: i32, base: i32, k: u32, bits: u32) -> u16 {
    let shift = 16 + k - (bits - 8);
    let v = (acc + (base << (16 + k)) + (1 << (shift - 1))) >> shift;
    v.clamp(0, (1 << bits) - 1) as u16
}

/// Y de um pixel em `bits` bits (coeficientes de [`YuvMatrix::coefficients`]).
pub fn luma(c: &[i32; 9], [r, g, b]: [u8; 3], bits: u32) -> u16 {
    level(
        c[0] * i32::from(r) + c[1] * i32::from(g) + c[2] * i32::from(b),
        16,
        0,
        bits,
    )
}

/// U e V de um bloco de `pixels` pixels (2 ou 4) em `bits` bits: `sum` =
/// soma de R, G e B deles.
pub fn chroma(c: &[i32; 9], sum: [i32; 3], pixels: u32, bits: u32) -> [u16; 2] {
    let k = pixels.trailing_zeros();
    let at = |i: usize| {
        level(
            c[i] * sum[0] + c[i + 1] * sum[1] + c[i + 2] * sum[2],
            128,
            k,
            bits,
        )
    };
    [at(3), at(6)]
}

/// Os 4 números de 32 bits de um grupo v210 de 6 pixels.
fn v210_pack(y: [u16; 6], u: [u16; 3], v: [u16; 3]) -> [u32; 4] {
    let w = |a: u16, b: u16, c: u16| u32::from(a) | (u32::from(b) << 10) | (u32::from(c) << 20);
    [
        w(u[0], y[0], v[0]),
        w(y[1], u[1], y[2]),
        w(v[1], y[3], u[2]),
        w(y[4], v[2], y[5]),
    ]
}

/// O contrário de [`v210_pack`].
fn v210_unpack(words: [u32; 4]) -> ([u16; 6], [u16; 3], [u16; 3]) {
    let at = |w: u32, n: u32| ((w >> (10 * n)) & 0x3ff) as u16;
    let [a, b, c, d] = words;
    (
        [at(a, 1), at(b, 0), at(b, 2), at(c, 1), at(d, 0), at(d, 2)],
        [at(a, 0), at(b, 1), at(c, 2)],
        [at(a, 2), at(c, 0), at(d, 1)],
    )
}

/// Quadro YUV no arranjo padrão do GStreamer (ver [`YuvLayout::planes`]).
#[derive(Clone, PartialEq, Eq)]
pub struct YuvFrame {
    format: YuvFormat,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl fmt::Debug for YuvFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("YuvFrame")
            .field("format", &self.format)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.data.len())
            .finish()
    }
}

impl YuvFrame {
    /// Cria um quadro validando o tamanho do buffer.
    pub fn new(width: u32, height: u32, format: YuvFormat, data: Vec<u8>) -> CoreResult<Self> {
        let expected = format.layout.byte_len(width, height);
        if data.len() != expected {
            return Err(CoreError::InvalidFrameSize {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            format,
            width,
            height,
            data,
        })
    }

    /// Converte um quadro RGBA (a conta de referência; o alfa é ignorado).
    pub fn from_rgba(frame: &VideoFrame, format: YuvFormat) -> Self {
        let (w, h) = (frame.width(), frame.height());
        let c = format.matrix.coefficients();
        let bits = format.layout.bits();
        let mut data = vec![0u8; format.layout.byte_len(w, h)];
        let planes = format.layout.planes(w, h);
        let src = frame.data();
        // Pixel (x, y), com as coordenadas presas à borda.
        let px = |x: u32, y: u32| {
            let (x, y) = (x.min(w.saturating_sub(1)), y.min(h.saturating_sub(1)));
            let i = (y as usize * w as usize + x as usize) * 4;
            src.get(i..i + 3).map_or([0, 0, 0], |p| [p[0], p[1], p[2]])
        };
        let sum = |pts: &[[u8; 3]]| {
            let mut s = [0i32; 3];
            for p in pts {
                for (s, v) in s.iter_mut().zip(p) {
                    *s += i32::from(*v);
                }
            }
            s
        };
        let mut put = |at: usize, bytes: &[u8]| {
            if let Some(d) = data.get_mut(at..at + bytes.len()) {
                d.copy_from_slice(bytes);
            }
        };
        match format.layout {
            YuvLayout::Nv12 => {
                let (Some(yp), Some(uvp)) = (planes.first(), planes.get(1)) else {
                    return Self::empty(w, h, format);
                };
                for y in 0..h {
                    for x in 0..w {
                        let v = luma(&c, px(x, y), bits) as u8;
                        put(y as usize * yp.stride + x as usize, &[v]);
                    }
                }
                for cy in 0..h.div_ceil(2) {
                    for cx in 0..w.div_ceil(2) {
                        let (x, y) = (2 * cx, 2 * cy);
                        let s = sum(&[px(x, y), px(x + 1, y), px(x, y + 1), px(x + 1, y + 1)]);
                        let [u, v] = chroma(&c, s, 4, bits);
                        let at = uvp.offset + cy as usize * uvp.stride + 2 * cx as usize;
                        put(at, &[u as u8, v as u8]);
                    }
                }
            }
            YuvLayout::Uyvy => {
                let stride = planes.first().map_or(0, |p| p.stride);
                for y in 0..h {
                    for cx in 0..w.div_ceil(2) {
                        let (a, b) = (px(2 * cx, y), px(2 * cx + 1, y));
                        let [u, v] = chroma(&c, sum(&[a, b]), 2, bits);
                        let (ya, yb) = (luma(&c, a, bits), luma(&c, b, bits));
                        let at = y as usize * stride + 4 * cx as usize;
                        put(at, &[u as u8, ya as u8, v as u8, yb as u8]);
                    }
                }
            }
            YuvLayout::V210 => {
                let stride = planes.first().map_or(0, |p| p.stride);
                for y in 0..h {
                    for group in 0..(stride / 16) as u32 {
                        let p: [[u8; 3]; 6] = std::array::from_fn(|i| px(6 * group + i as u32, y));
                        let ys = p.map(|p| luma(&c, p, bits));
                        let uv: [[u16; 2]; 3] = std::array::from_fn(|j| {
                            chroma(&c, sum(&[p[2 * j], p[2 * j + 1]]), 2, bits)
                        });
                        let words = v210_pack(ys, uv.map(|c| c[0]), uv.map(|c| c[1]));
                        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
                        put(y as usize * stride + 16 * group as usize, &bytes);
                    }
                }
            }
        }
        Self {
            format,
            width: w,
            height: h,
            data,
        }
    }

    fn empty(width: u32, height: u32, format: YuvFormat) -> Self {
        Self {
            format,
            width,
            height,
            data: vec![0; format.layout.byte_len(width, height)],
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn format(&self) -> YuvFormat {
        self.format
    }

    /// Os bytes, no arranjo do GStreamer.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// O grupo v210 que contém o pixel (x, y).
    fn v210_group(&self, x: u32, y: u32) -> Option<([u16; 6], [u16; 3], [u16; 3])> {
        let stride = self
            .format
            .layout
            .planes(self.width, self.height)
            .first()?
            .stride;
        let at = y as usize * stride + 16 * (x / 6) as usize;
        let b = self.data.get(at..at + 16)?;
        let word =
            |i: usize| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        Some(v210_unpack([word(0), word(1), word(2), word(3)]))
    }

    /// Y do pixel (x, y).
    pub fn luma_at(&self, x: u32, y: u32) -> Option<u16> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let planes = self.format.layout.planes(self.width, self.height);
        let p = planes.first()?;
        let byte = |at: usize| self.data.get(at).map(|v| u16::from(*v));
        match self.format.layout {
            YuvLayout::Nv12 => byte(y as usize * p.stride + x as usize),
            YuvLayout::Uyvy => byte(y as usize * p.stride + 2 * x as usize + 1),
            YuvLayout::V210 => self.v210_group(x, y).map(|(ys, ..)| ys[(x % 6) as usize]),
        }
    }

    /// U e V do bloco que contém o pixel (x, y).
    pub fn chroma_at(&self, x: u32, y: u32) -> Option<[u16; 2]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let planes = self.format.layout.planes(self.width, self.height);
        let pair = |at: usize, gap: usize| {
            let u = self.data.get(at)?;
            let v = self.data.get(at + gap)?;
            Some([u16::from(*u), u16::from(*v)])
        };
        match self.format.layout {
            YuvLayout::Nv12 => {
                let p = planes.get(1)?;
                pair(
                    p.offset + (y / 2) as usize * p.stride + 2 * (x / 2) as usize,
                    1,
                )
            }
            YuvLayout::Uyvy => {
                let p = planes.first()?;
                pair(y as usize * p.stride + 4 * (x / 2) as usize, 2)
            }
            YuvLayout::V210 => self.v210_group(x, y).map(|(_, u, v)| {
                let j = ((x % 6) / 2) as usize;
                [u[j], v[j]]
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [YuvMatrix; 3] = [YuvMatrix::Bt601, YuvMatrix::Bt709, YuvMatrix::Bt2020];

    #[test]
    fn white_black_and_gray_land_on_the_limits() {
        for m in ALL {
            let c = m.coefficients();
            assert_eq!(luma(&c, [255; 3], 8), 235);
            assert_eq!(luma(&c, [0; 3], 8), 16);
            assert_eq!(chroma(&c, [4 * 128; 3], 4, 8), [128, 128]);
            assert_eq!(chroma(&c, [4 * 255; 3], 4, 8), [128, 128]);
            assert_eq!(chroma(&c, [0; 3], 4, 8), [128, 128]);
            assert_eq!(chroma(&c, [2 * 255; 3], 2, 8), [128, 128]);
            // 10 bits: o mesmo ×4.
            assert_eq!(luma(&c, [255; 3], 10), 940);
            assert_eq!(luma(&c, [0; 3], 10), 64);
            assert_eq!(chroma(&c, [2 * 200; 3], 2, 10), [512, 512]);
        }
    }

    #[test]
    fn primaries_match_the_standard() {
        // Valores de tabela (faixa limitada, 8 bits).
        let c = YuvMatrix::Bt709.coefficients();
        assert_eq!(luma(&c, [255, 0, 0], 8), 63);
        assert_eq!(chroma(&c, [4 * 255, 0, 0], 4, 8), [102, 240]);
        assert_eq!(luma(&c, [0, 0, 255], 8), 32);
        assert_eq!(chroma(&c, [0, 0, 4 * 255], 4, 8), [240, 118]);
        let c = YuvMatrix::Bt601.coefficients();
        assert_eq!(luma(&c, [255, 0, 0], 8), 81);
        assert_eq!(chroma(&c, [4 * 255, 0, 0], 4, 8), [90, 240]);
        let c = YuvMatrix::Bt2020.coefficients();
        assert_eq!(luma(&c, [255, 0, 0], 8), 74);
        assert_eq!(chroma(&c, [2 * 255, 0, 0], 2, 8), [97, 240]);
        // 10 bits: azul puro tem U no topo (960).
        assert_eq!(chroma(&c, [0, 0, 2 * 255], 2, 10)[0], 960);
    }

    #[test]
    fn matrix_follows_the_height() {
        assert_eq!(YuvMatrix::for_height(486), YuvMatrix::Bt601);
        assert_eq!(YuvMatrix::for_height(1080), YuvMatrix::Bt709);
        assert_eq!(YuvMatrix::for_height(2160), YuvMatrix::Bt709);
        assert_eq!(YuvMatrix::gstreamer_default(576), YuvMatrix::Bt601);
        assert_eq!(YuvMatrix::gstreamer_default(1080), YuvMatrix::Bt709);
        assert_eq!(YuvMatrix::gstreamer_default(2160), YuvMatrix::Bt2020);
    }

    #[test]
    fn layout_is_the_gstreamer_default() {
        let nv12 = YuvLayout::Nv12;
        // 1920×1080: linha de 1920 bytes, U/V depois de 1080 linhas.
        let p = nv12.planes(1920, 1080);
        assert_eq!((p[0].stride, p[1].offset), (1920, 1920 * 1080));
        assert_eq!(nv12.byte_len(1920, 1080), 1920 * 1080 * 3 / 2);
        // Ímpar: linha arredondada para 4 e uma linha a mais no Y.
        let p = nv12.planes(321, 181);
        assert_eq!((p[0].stride, p[1].offset, p[1].rows), (324, 324 * 182, 91));
        assert_eq!(nv12.byte_len(321, 181), 324 * 182 + 324 * 91);
        // UYVY: 2 bytes por pixel, linha arredondada para 4.
        assert_eq!(YuvLayout::Uyvy.byte_len(1920, 1080), 1920 * 2 * 1080);
        assert_eq!(YuvLayout::Uyvy.planes(321, 3)[0].stride, 644);
        // v210: 128 bytes a cada 48 pixels.
        assert_eq!(YuvLayout::V210.planes(1920, 1080)[0].stride, 5120);
        assert_eq!(YuvLayout::V210.planes(1280, 720)[0].stride, 27 * 128);
        assert_eq!(YuvLayout::V210.byte_len(720, 486), 15 * 128 * 486);
    }

    fn sample() -> VideoFrame {
        // 7×3 com cores diferentes: as bordas ímpares repetem o último pixel.
        let mut data = Vec::new();
        for i in 0..21u8 {
            data.extend_from_slice(&[i * 12, 255 - i * 9, i * 5, 255]);
        }
        VideoFrame::new(7, 3, data).expect("quadro")
    }

    fn rgb(f: &VideoFrame, x: u32, y: u32) -> [u8; 3] {
        let [r, g, b, _] = f
            .pixel(x.min(f.width() - 1), y.min(f.height() - 1))
            .expect("pixel");
        [r, g, b]
    }

    fn sum(f: &VideoFrame, pts: &[(u32, u32)]) -> [i32; 3] {
        let mut s = [0i32; 3];
        for &(x, y) in pts {
            for (s, v) in s.iter_mut().zip(rgb(f, x, y)) {
                *s += i32::from(v);
            }
        }
        s
    }

    #[test]
    fn nv12_takes_each_block_from_its_four_pixels() {
        let f = sample();
        let format = YuvFormat::new(YuvLayout::Nv12, YuvMatrix::Bt709);
        let n = YuvFrame::from_rgba(&f, format);
        let c = YuvMatrix::Bt709.coefficients();
        for y in 0..3 {
            for x in 0..7 {
                assert_eq!(n.luma_at(x, y), Some(luma(&c, rgb(&f, x, y), 8)));
            }
        }
        let block = |x: u32, y: u32| {
            let s = sum(&f, &[(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]);
            Some(chroma(&c, s, 4, 8))
        };
        assert_eq!(n.chroma_at(0, 0), block(0, 0));
        assert_eq!(n.chroma_at(6, 2), block(6, 2));
        assert_eq!(n.chroma_at(5, 1), block(4, 0));
        assert!(YuvFrame::new(3, 3, format, vec![0; 5]).is_err());
    }

    #[test]
    fn uyvy_and_v210_take_each_pair_from_its_two_pixels() {
        let f = sample();
        for (layout, bits) in [(YuvLayout::Uyvy, 8), (YuvLayout::V210, 10)] {
            let format = YuvFormat::new(layout, YuvMatrix::Bt2020);
            let n = YuvFrame::from_rgba(&f, format);
            assert_eq!(n.data().len(), layout.byte_len(7, 3), "{layout:?}");
            let c = YuvMatrix::Bt2020.coefficients();
            for y in 0..3 {
                for x in 0..7 {
                    assert_eq!(n.luma_at(x, y), Some(luma(&c, rgb(&f, x, y), bits)));
                    let pair = 2 * (x / 2);
                    let s = sum(&f, &[(pair, y), (pair + 1, y)]);
                    assert_eq!(n.chroma_at(x, y), Some(chroma(&c, s, 2, bits)), "{x},{y}");
                }
            }
        }
        // Os bytes do UYVY na ordem U, Y, V, Y.
        let n = YuvFrame::from_rgba(&f, YuvFormat::new(YuvLayout::Uyvy, YuvMatrix::Bt709));
        let c = YuvMatrix::Bt709.coefficients();
        let [u, v] = chroma(&c, sum(&f, &[(0, 0), (1, 0)]), 2, 8);
        let (y0, y1) = (luma(&c, rgb(&f, 0, 0), 8), luma(&c, rgb(&f, 1, 0), 8));
        assert_eq!(&n.data()[..4], &[u as u8, y0 as u8, v as u8, y1 as u8]);
    }

    #[test]
    fn v210_packs_like_gstreamer() {
        let y = [64, 940, 100, 200, 300, 400];
        let (u, v) = ([512, 960, 64], [600, 700, 800]);
        let words = v210_pack(y, u, v);
        assert_eq!(words[0], 512 | (64 << 10) | (600 << 20));
        assert_eq!(words[1], 940 | (960 << 10) | (100 << 20));
        assert_eq!(words[2], 700 | (200 << 10) | (64 << 20));
        assert_eq!(words[3], 300 | (800 << 10) | (400 << 20));
        assert_eq!(v210_unpack(words), (y, u, v));
    }
}
