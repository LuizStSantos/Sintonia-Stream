//! Quadros NV12 (4:2:0) para os encoders.
//!
//! A placa de vídeo entrega o Program já em NV12 (ADR 0006, fase 3): os
//! encoders não precisam converter RGBA no processador. [`Nv12Frame::from_rgba`]
//! é a conta de referência, em inteiros: a placa faz exatamente a mesma (os
//! testes comparam byte a byte).
//!
//! Faixa limitada (Y 16–235, U/V 16–240), como os encoders esperam. Cor de cada
//! bloco 2×2 = média dos 4 pixels (nas bordas de tamanho ímpar, o pixel da
//! borda conta de novo).

use std::fmt;

use crate::error::{CoreError, CoreResult};
use crate::frame::VideoFrame;

/// Matriz de cor RGB → YUV.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvMatrix {
    /// SD (até 576 linhas).
    Bt601,
    /// HD e acima.
    Bt709,
}

impl YuvMatrix {
    /// A matriz usual para quadros de `height` linhas (a mesma que o
    /// GStreamer escolhe para a saída).
    pub fn for_height(height: u32) -> Self {
        if height > 576 {
            Self::Bt709
        } else {
            Self::Bt601
        }
    }

    /// Nome da colorimetria nos caps do GStreamer.
    pub fn colorimetry(self) -> &'static str {
        match self {
            Self::Bt601 => "bt601",
            Self::Bt709 => "bt709",
        }
    }

    /// Coeficientes em ponto fixo (×65536), linhas Y, U e V (R, G, B).
    /// Cada linha soma o valor exato: branco vira Y 235 e cinza, U/V 128.
    pub fn coefficients(self) -> [i32; 9] {
        let (kr, kb) = match self {
            Self::Bt601 => (0.299_f64, 0.114_f64),
            Self::Bt709 => (0.2126_f64, 0.0722_f64),
        };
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

/// Y de um pixel (coeficientes de [`YuvMatrix::coefficients`]).
pub fn luma(c: &[i32; 9], r: u8, g: u8, b: u8) -> u8 {
    let v =
        (c[0] * i32::from(r) + c[1] * i32::from(g) + c[2] * i32::from(b) + (16 << 16) + (1 << 15))
            >> 16;
    v.clamp(0, 255) as u8
}

/// U e V de um bloco: `sum` = soma de R, G e B dos 4 pixels.
pub fn chroma(c: &[i32; 9], sum: [i32; 3]) -> [u8; 2] {
    let at = |k: usize| {
        let v =
            (c[k] * sum[0] + c[k + 1] * sum[1] + c[k + 2] * sum[2] + (128 << 18) + (1 << 17)) >> 18;
        v.clamp(0, 255) as u8
    };
    [at(3), at(6)]
}

/// Quadro NV12: plano Y e, depois, U e V intercalados em meia resolução, no
/// arranjo padrão do GStreamer (linhas de [`Nv12Frame::stride`] bytes).
#[derive(Clone, PartialEq, Eq)]
pub struct Nv12Frame {
    width: u32,
    height: u32,
    matrix: YuvMatrix,
    data: Vec<u8>,
}

impl fmt::Debug for Nv12Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Nv12Frame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("matrix", &self.matrix)
            .field("bytes", &self.data.len())
            .finish()
    }
}

impl Nv12Frame {
    /// Bytes por linha (dos dois planos): a largura arredondada para 4.
    pub fn stride(width: u32) -> usize {
        (width as usize).next_multiple_of(4)
    }

    /// Onde começa o plano U/V.
    pub fn uv_offset(width: u32, height: u32) -> usize {
        Self::stride(width) * (height as usize).next_multiple_of(2)
    }

    /// Tamanho do quadro em bytes.
    pub fn byte_len(width: u32, height: u32) -> usize {
        Self::uv_offset(width, height) + Self::stride(width) * (height as usize).div_ceil(2)
    }

    /// Cria um quadro validando o tamanho do buffer.
    pub fn new(width: u32, height: u32, matrix: YuvMatrix, data: Vec<u8>) -> CoreResult<Self> {
        let expected = Self::byte_len(width, height);
        if data.len() != expected {
            return Err(CoreError::InvalidFrameSize {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            matrix,
            data,
        })
    }

    /// Converte um quadro RGBA (a conta de referência; o alfa é ignorado).
    pub fn from_rgba(frame: &VideoFrame, matrix: YuvMatrix) -> Self {
        let (w, h) = (frame.width(), frame.height());
        let c = matrix.coefficients();
        let stride = Self::stride(w);
        let mut data = vec![0u8; Self::byte_len(w, h)];
        let src = frame.data();
        let px = |x: u32, y: u32| {
            let i = (y as usize * w as usize + x as usize) * 4;
            src.get(i..i + 3).map_or([0, 0, 0], |p| [p[0], p[1], p[2]])
        };
        for y in 0..h {
            let row = y as usize * stride;
            for x in 0..w {
                let [r, g, b] = px(x, y);
                if let Some(d) = data.get_mut(row + x as usize) {
                    *d = luma(&c, r, g, b);
                }
            }
        }
        let uv = Self::uv_offset(w, h);
        for cy in 0..h.div_ceil(2) {
            let (y0, y1) = (2 * cy, (2 * cy + 1).min(h - 1));
            for cx in 0..w.div_ceil(2) {
                let (x0, x1) = (2 * cx, (2 * cx + 1).min(w - 1));
                let mut sum = [0i32; 3];
                for p in [px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1)] {
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += i32::from(v);
                    }
                }
                let at = uv + cy as usize * stride + 2 * cx as usize;
                if let Some(d) = data.get_mut(at..at + 2) {
                    d.copy_from_slice(&chroma(&c, sum));
                }
            }
        }
        Self {
            width: w,
            height: h,
            matrix,
            data,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn matrix(&self) -> YuvMatrix {
        self.matrix
    }

    /// Os bytes (plano Y e depois U/V).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Y do pixel (x, y).
    pub fn luma_at(&self, x: u32, y: u32) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.data
            .get(y as usize * Self::stride(self.width) + x as usize)
            .copied()
    }

    /// U e V do bloco 2×2 que contém o pixel (x, y).
    pub fn chroma_at(&self, x: u32, y: u32) -> Option<[u8; 2]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = Self::uv_offset(self.width, self.height)
            + (y / 2) as usize * Self::stride(self.width)
            + 2 * (x / 2) as usize;
        self.data.get(at..at + 2).map(|p| [p[0], p[1]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_black_and_gray_land_on_the_limits() {
        for m in [YuvMatrix::Bt601, YuvMatrix::Bt709] {
            let c = m.coefficients();
            assert_eq!(luma(&c, 255, 255, 255), 235);
            assert_eq!(luma(&c, 0, 0, 0), 16);
            assert_eq!(chroma(&c, [4 * 128; 3]), [128, 128]);
            assert_eq!(chroma(&c, [4 * 255; 3]), [128, 128]);
            assert_eq!(chroma(&c, [0; 3]), [128, 128]);
        }
    }

    #[test]
    fn primaries_match_the_standard() {
        // Valores de tabela (faixa limitada, 8 bits).
        let c = YuvMatrix::Bt709.coefficients();
        assert_eq!(luma(&c, 255, 0, 0), 63);
        assert_eq!(chroma(&c, [4 * 255, 0, 0]), [102, 240]);
        assert_eq!(luma(&c, 0, 0, 255), 32);
        assert_eq!(chroma(&c, [0, 0, 4 * 255]), [240, 118]);
        let c = YuvMatrix::Bt601.coefficients();
        assert_eq!(luma(&c, 255, 0, 0), 81);
        assert_eq!(chroma(&c, [4 * 255, 0, 0]), [90, 240]);
    }

    #[test]
    fn layout_is_the_gstreamer_default() {
        // 1920×1080: linha de 1920 bytes, U/V depois de 1080 linhas.
        assert_eq!(Nv12Frame::stride(1920), 1920);
        assert_eq!(Nv12Frame::uv_offset(1920, 1080), 1920 * 1080);
        assert_eq!(Nv12Frame::byte_len(1920, 1080), 1920 * 1080 * 3 / 2);
        // Ímpar: linha arredondada para 4 e uma linha a mais no Y.
        assert_eq!(Nv12Frame::stride(321), 324);
        assert_eq!(Nv12Frame::uv_offset(321, 181), 324 * 182);
        assert_eq!(Nv12Frame::byte_len(321, 181), 324 * 182 + 324 * 91);
    }

    #[test]
    fn converts_each_block_from_its_four_pixels() {
        // 3×3 com cores diferentes: a borda ímpar repete o último pixel.
        let mut data = Vec::new();
        for i in 0..9u8 {
            data.extend_from_slice(&[i * 28, 255 - i * 20, i * 9, 255]);
        }
        let f = VideoFrame::new(3, 3, data).expect("quadro");
        let n = Nv12Frame::from_rgba(&f, YuvMatrix::Bt709);
        let c = YuvMatrix::Bt709.coefficients();
        let px = |x: u32, y: u32| f.pixel(x, y).expect("pixel");
        for y in 0..3 {
            for x in 0..3 {
                let [r, g, b, _] = px(x, y);
                assert_eq!(n.luma_at(x, y), Some(luma(&c, r, g, b)));
            }
        }
        let sum = |pts: [(u32, u32); 4]| {
            let mut s = [0i32; 3];
            for (x, y) in pts {
                let p = px(x, y);
                for k in 0..3 {
                    s[k] += i32::from(p[k]);
                }
            }
            s
        };
        assert_eq!(
            n.chroma_at(0, 0),
            Some(chroma(&c, sum([(0, 0), (1, 0), (0, 1), (1, 1)])))
        );
        assert_eq!(
            n.chroma_at(2, 2),
            Some(chroma(&c, sum([(2, 2), (2, 2), (2, 2), (2, 2)])))
        );
        assert_eq!(
            n.chroma_at(2, 0),
            Some(chroma(&c, sum([(2, 0), (2, 0), (2, 1), (2, 1)])))
        );
        assert!(Nv12Frame::new(3, 3, YuvMatrix::Bt709, vec![0; 5]).is_err());
    }
}
