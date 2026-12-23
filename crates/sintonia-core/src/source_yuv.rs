//! Quadro de uma entrada no formato de origem (ADR 0006, fase 4).
//!
//! Com o mixer na placa de vídeo, a entrada entrega o YUV que chega do
//! decodificador, da câmera ou da placa de captura, no tamanho de origem —
//! sem converter para RGBA nem escalar no processador. A placa converte e
//! encaixa no quadro do projeto. [`SourceYuv::to_rgba`] é a mesma conta no
//! processador: a referência dos testes da placa e o caminho de quem, no
//! processador, precisa do RGBA (um monitor da entrada aberto, por exemplo).
//!
//! A conta, ponto a ponto do quadro do projeto:
//! - fora do encaixe ([`Fit`]): preto opaco (as tarjas do `videoscale`);
//! - dentro: a posição na origem (pelo centro do pixel), Y e a cor (U, V)
//!   bilineares — a amostra de cor no centro do bloco dela — e a matriz e a
//!   faixa da origem ([`ToRgb`]).
//!
//! Quadro entrelaçado (1080i): vem inteiro, com os dois campos, e diz qual
//! deles mostrar ([`Field`]). As linhas do outro campo são refeitas pela média
//! das vizinhas do campo mostrado, plano a plano, antes de tudo — a conta do
//! método linear do `deinterlace` do GStreamer. A entrada publica o mesmo
//! quadro duas vezes, um campo de cada vez, como o `deinterlace` faria.

use std::fmt;

use rayon::prelude::*;

use crate::error::{CoreError, CoreResult};
use crate::frame::SharedBytes;
use crate::yuv::YuvMatrix;

/// Como os bytes de origem estão arrumados (o `format` nos caps do GStreamer).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceLayout {
    /// 4:2:0: plano Y e depois U/V intercalados (decodificadores de vídeo).
    Nv12,
    /// 4:2:0: planos Y, U e V (decodificadores de software, MJPEG).
    I420,
    /// 4:2:2: U Y V Y (placas Blackmagic, NDI).
    Uyvy,
    /// 4:2:2: Y U Y V (câmeras USB).
    Yuy2,
}

impl SourceLayout {
    /// Os que a placa converte; outro formato fica no RGBA de sempre.
    pub fn from_gst(format: &str) -> Option<Self> {
        match format {
            "NV12" => Some(Self::Nv12),
            "I420" => Some(Self::I420),
            "UYVY" => Some(Self::Uyvy),
            "YUY2" => Some(Self::Yuy2),
            _ => None,
        }
    }

    pub fn gst_format(self) -> &'static str {
        match self {
            Self::Nv12 => "NV12",
            Self::I420 => "I420",
            Self::Uyvy => "UYVY",
            Self::Yuy2 => "YUY2",
        }
    }

    /// Quantos planos o quadro tem.
    pub fn planes(self) -> usize {
        match self {
            Self::Nv12 => 2,
            Self::I420 => 3,
            Self::Uyvy | Self::Yuy2 => 1,
        }
    }

    /// Cor em metade das linhas (4:2:0); senão em todas (4:2:2).
    pub fn half_rows(self) -> bool {
        matches!(self, Self::Nv12 | Self::I420)
    }

    /// Amostras de cor (U, V) de um quadro `width`×`height`: colunas e linhas.
    pub fn chroma_size(self, width: u32, height: u32) -> (u32, u32) {
        let columns = width.div_ceil(2);
        let rows = if self.half_rows() {
            height.div_ceil(2)
        } else {
            height
        };
        (columns, rows)
    }

    /// Bytes usados em cada linha do plano `plane` e quantas linhas ele tem.
    pub fn plane_size(self, plane: usize, width: u32, height: u32) -> Option<(usize, usize)> {
        let (cw, ch) = self.chroma_size(width, height);
        let (w, h, cw, ch) = (width as usize, height as usize, cw as usize, ch as usize);
        match (self, plane) {
            (Self::Nv12 | Self::I420, 0) => Some((w, h)),
            (Self::Nv12, 1) => Some((2 * cw, ch)),
            (Self::I420, 1 | 2) => Some((cw, ch)),
            (Self::Uyvy | Self::Yuy2, 0) => Some((4 * cw, h)),
            _ => None,
        }
    }
}

/// Campo de um quadro entrelaçado que aparece agora: as linhas pares são o
/// de cima (`Top`), as ímpares o de baixo (`Bottom`) — também nos planos de
/// cor, que no 4:2:0 entrelaçado alternam do mesmo jeito.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Top,
    Bottom,
}

impl Field {
    pub fn other(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    /// A linha `y` é deste campo.
    pub fn has_row(self, y: usize) -> bool {
        y.is_multiple_of(2) == (self == Self::Top)
    }

    /// Linhas de um plano de `rows` que dão a linha `y` com este campo à
    /// mostra: a própria, se é dele; senão a de cima e a de baixo (na borda,
    /// a única vizinha duas vezes).
    pub fn rows_for(field: Option<Self>, y: usize, rows: usize) -> (usize, usize) {
        match field {
            Some(f) if rows >= 2 && !f.has_row(y) => {
                let above = if y >= 1 { y - 1 } else { y + 1 };
                let below = if y + 1 < rows { y + 1 } else { y - 1 };
                (above, below)
            }
            _ => (y, y),
        }
    }
}

/// Média de dois níveis, arredondada para cima (o `avgub` do GStreamer).
fn mean(a: u8, b: u8) -> u8 {
    (u16::from(a) + u16::from(b)).div_ceil(2) as u8
}

/// Faixa dos valores: limitada (16–235, vídeo) ou cheia (0–255, JPEG).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum YuvRange {
    Limited,
    Full,
}

/// Onde a imagem de origem fica no quadro do projeto (pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fit {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Fit {
    /// O quadro inteiro.
    pub fn full((width, height): (u32, u32)) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// Encaixe de uma imagem `width`×`height` (pixels na proporção `par`) no
    /// quadro `canvas`, como o `videoscale` com bordas: mantém a proporção,
    /// centraliza e deixa tarjas onde sobra. Mesma proporção (até 1 pixel de
    /// diferença): ocupa o quadro inteiro.
    pub fn inside(width: u32, height: u32, par: (u32, u32), canvas: (u32, u32)) -> Self {
        let full = Self::full(canvas);
        let (cw, ch) = (u64::from(canvas.0), u64::from(canvas.1));
        // Largura e altura de exibição (multiplicadas pelos dois lados da proporção).
        let dw = u64::from(width) * u64::from(par.0.max(1));
        let dh = u64::from(height) * u64::from(par.1.max(1));
        if dw == 0 || dh == 0 || cw == 0 || ch == 0 {
            return full;
        }
        let (fw, fh) = if dw * ch > cw * dh {
            (cw, (cw * dh / dw / 2 * 2).clamp(2, ch))
        } else {
            ((ch * dw / dh / 2 * 2).clamp(2, cw), ch)
        };
        if cw - fw < 2 && ch - fh < 2 {
            return full;
        }
        Self {
            x: ((cw - fw) / 2) as u32,
            y: ((ch - fh) / 2) as u32,
            width: fw as u32,
            height: fh as u32,
        }
    }

    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && y >= self.y && x - self.x < self.width && y - self.y < self.height
    }
}

/// Um plano nos bytes do quadro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePlane {
    /// Onde começa.
    pub offset: usize,
    /// Bytes de uma linha para a próxima.
    pub stride: usize,
}

/// A conta de um ponto YUV (0–255, já interpolado) para RGB. Os números vão
/// prontos para a placa, e os dois lados fazem as mesmas contas na mesma
/// ordem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToRgb {
    /// Y: (Y − `y_offset`) × `y_scale`.
    pub y_offset: f32,
    pub y_scale: f32,
    /// U e V: (C − 128) × `c_scale`.
    pub c_scale: f32,
    /// R = Y + `cr_r`·V; G = Y − `cb_g`·U − `cr_g`·V; B = Y + `cb_b`·U.
    pub cr_r: f32,
    pub cb_g: f32,
    pub cr_g: f32,
    pub cb_b: f32,
}

impl ToRgb {
    pub fn new(matrix: YuvMatrix, range: YuvRange) -> Self {
        let (kr, kb) = matrix.kr_kb();
        let kg = 1.0 - kr - kb;
        let (y_offset, y_scale, c_scale) = match range {
            YuvRange::Limited => (16.0, 255.0 / 219.0, 255.0 / 224.0),
            YuvRange::Full => (0.0, 1.0, 1.0),
        };
        Self {
            y_offset,
            y_scale: y_scale as f32,
            c_scale: c_scale as f32,
            cr_r: (2.0 * (1.0 - kr)) as f32,
            cb_g: (2.0 * kb * (1.0 - kb) / kg) as f32,
            cr_g: (2.0 * kr * (1.0 - kr) / kg) as f32,
            cb_b: (2.0 * (1.0 - kb)) as f32,
        }
    }

    /// Um ponto.
    pub fn rgb(&self, y: f32, u: f32, v: f32) -> [u8; 3] {
        let yy = (y - self.y_offset) * self.y_scale;
        let cb = (u - 128.0) * self.c_scale;
        let cr = (v - 128.0) * self.c_scale;
        let r = yy + self.cr_r * cr;
        let g = yy - self.cb_g * cb - self.cr_g * cr;
        let b = yy + self.cb_b * cb;
        [to_u8(r), to_u8(g), to_u8(b)]
    }
}

fn to_u8(v: f32) -> u8 {
    (v + 0.5).floor().clamp(0.0, 255.0) as u8
}

/// Quadro de uma entrada no YUV de origem, com o encaixe no quadro do projeto.
#[derive(Clone)]
pub struct SourceYuv {
    layout: SourceLayout,
    width: u32,
    height: u32,
    matrix: YuvMatrix,
    range: YuvRange,
    planes: Vec<SourcePlane>,
    data: SharedBytes,
    canvas: (u32, u32),
    fit: Fit,
    /// Entrelaçado: o campo à mostra (o outro é refeito).
    field: Option<Field>,
}

impl fmt::Debug for SourceYuv {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceYuv")
            .field("layout", &self.layout)
            .field("size", &(self.width, self.height))
            .field("matrix", &self.matrix)
            .field("range", &self.range)
            .field("canvas", &self.canvas)
            .field("fit", &self.fit)
            .field("field", &self.field)
            .finish_non_exhaustive()
    }
}

/// As duas amostras vizinhas de uma posição e o peso da segunda.
type Tap = (usize, usize, f32);

/// As amostras vizinhas de `pos` numa linha de `n` (bordas repetidas).
fn taps(pos: f32, n: usize) -> Tap {
    let first = pos.floor();
    let weight = pos - first;
    let last = n.saturating_sub(1) as f32;
    let a = first.clamp(0.0, last) as usize;
    let b = (first + 1.0).clamp(0.0, last) as usize;
    (a, b, weight)
}

/// Bilinear: `a` e `b` na linha de cima, `c` e `d` na de baixo.
fn lerp2(a: f32, b: f32, c: f32, d: f32, fx: f32, fy: f32) -> f32 {
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    top + (bottom - top) * fy
}

impl SourceYuv {
    /// Monta o quadro conferindo que cada plano cabe nos bytes.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        layout: SourceLayout,
        (width, height): (u32, u32),
        matrix: YuvMatrix,
        range: YuvRange,
        planes: Vec<SourcePlane>,
        data: SharedBytes,
        canvas: (u32, u32),
        fit: Fit,
    ) -> CoreResult<Self> {
        let bad = |why: &str| Err(CoreError::InvalidVideoFormat(why.to_owned()));
        if width == 0 || height == 0 || canvas.0 == 0 || canvas.1 == 0 {
            return bad("quadro sem tamanho");
        }
        if planes.len() != layout.planes() {
            return bad("número de planos errado");
        }
        if fit.width == 0
            || fit.height == 0
            || u64::from(fit.x) + u64::from(fit.width) > u64::from(canvas.0)
            || u64::from(fit.y) + u64::from(fit.height) > u64::from(canvas.1)
        {
            return bad("encaixe fora do quadro");
        }
        let len = (*data).as_ref().len();
        for (i, plane) in planes.iter().enumerate() {
            let Some((row, rows)) = layout.plane_size(i, width, height) else {
                return bad("plano a mais");
            };
            let end = plane.offset + plane.stride * (rows - 1) + row;
            if plane.stride < row || end > len {
                return Err(CoreError::InvalidFrameSize {
                    expected: end,
                    actual: len,
                });
            }
        }
        Ok(Self {
            layout,
            width,
            height,
            matrix,
            range,
            planes,
            data,
            canvas,
            fit,
            field: None,
        })
    }

    /// O mesmo quadro mostrando o campo `field` (`None`: progressivo). Divide
    /// os bytes, sem cópia.
    pub fn with_field(mut self, field: Option<Field>) -> Self {
        self.field = field;
        self
    }

    /// Entrelaçado: o campo à mostra.
    pub fn field(&self) -> Option<Field> {
        self.field
    }

    /// Os bytes, para saber se dois quadros dividem a mesma memória (os dois
    /// campos de um quadro entrelaçado).
    pub fn bytes(&self) -> &SharedBytes {
        &self.data
    }

    pub fn layout(&self) -> SourceLayout {
        self.layout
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

    pub fn range(&self) -> YuvRange {
        self.range
    }

    /// Tamanho do quadro do projeto.
    pub fn canvas(&self) -> (u32, u32) {
        self.canvas
    }

    pub fn fit(&self) -> Fit {
        self.fit
    }

    pub fn planes(&self) -> &[SourcePlane] {
        &self.planes
    }

    /// Todos os bytes (os planos ficam em `planes`).
    pub fn data(&self) -> &[u8] {
        (*self.data).as_ref()
    }

    fn byte(&self, plane: usize, x: usize, y: usize) -> u8 {
        self.planes
            .get(plane)
            .and_then(|p| self.data().get(p.offset + y * p.stride + x))
            .copied()
            .unwrap_or(0)
    }

    /// Y do pixel (`x`, `y`) da origem.
    pub fn luma(&self, x: usize, y: usize) -> u8 {
        match self.layout {
            SourceLayout::Nv12 | SourceLayout::I420 => self.byte(0, x, y),
            SourceLayout::Uyvy => self.byte(0, 4 * (x / 2) + 1 + 2 * (x % 2), y),
            SourceLayout::Yuy2 => self.byte(0, 4 * (x / 2) + 2 * (x % 2), y),
        }
    }

    /// U e V da amostra de cor (`x`, `y`).
    pub fn chroma(&self, x: usize, y: usize) -> [u8; 2] {
        match self.layout {
            SourceLayout::Nv12 => [self.byte(1, 2 * x, y), self.byte(1, 2 * x + 1, y)],
            SourceLayout::I420 => [self.byte(1, x, y), self.byte(2, x, y)],
            SourceLayout::Uyvy => [self.byte(0, 4 * x, y), self.byte(0, 4 * x + 2, y)],
            SourceLayout::Yuy2 => [self.byte(0, 4 * x + 1, y), self.byte(0, 4 * x + 3, y)],
        }
    }

    /// Y do pixel (`x`, `y`) como aparece: com o campo à mostra, as linhas do
    /// outro são a média das vizinhas.
    pub fn shown_luma(&self, x: usize, y: usize) -> u8 {
        let (a, b) = Field::rows_for(self.field, y, self.height as usize);
        if a == b {
            self.luma(x, a)
        } else {
            mean(self.luma(x, a), self.luma(x, b))
        }
    }

    /// U e V da amostra de cor (`x`, `y`) como aparece (ver
    /// [`SourceYuv::shown_luma`]).
    pub fn shown_chroma(&self, x: usize, y: usize) -> [u8; 2] {
        let rows = self.layout.chroma_size(self.width, self.height).1 as usize;
        let (a, b) = Field::rows_for(self.field, y, rows);
        if a == b {
            return self.chroma(x, a);
        }
        let (p, q) = (self.chroma(x, a), self.chroma(x, b));
        [mean(p[0], q[0]), mean(p[1], q[1])]
    }

    /// Escala da origem por pixel do encaixe (largura e altura): a mesma
    /// que vai para a placa.
    pub fn scale(&self) -> (f32, f32) {
        (
            self.width as f32 / self.fit.width as f32,
            self.height as f32 / self.fit.height as f32,
        )
    }

    /// Posição na origem (luma) do centro do ponto `d` do quadro, numa
    /// direção: `start` = onde o encaixe começa.
    pub fn source_pos(d: u32, start: u32, scale: f32) -> f32 {
        (d.saturating_sub(start) as f32 + 0.5) * scale - 0.5
    }

    /// Posição da amostra de cor para a posição `pos` da luma (metade da
    /// resolução, amostra no centro do bloco).
    pub fn chroma_pos(pos: f32) -> f32 {
        (pos + 0.5) * 0.5 - 0.5
    }

    /// O quadro do projeto em RGBA (opaco). É a referência da placa: mesmas
    /// contas, na mesma ordem. Processador inteiro (linhas em paralelo).
    pub fn to_rgba(&self) -> Vec<u8> {
        let (cw, ch) = (self.canvas.0 as usize, self.canvas.1 as usize);
        let fit = self.fit;
        let (sx, sy) = self.scale();
        let conv = ToRgb::new(self.matrix, self.range);
        let (w, h) = (self.width as usize, self.height as usize);
        let (chw, chh) = self.layout.chroma_size(self.width, self.height);
        let (chw, chh) = (chw as usize, chh as usize);
        let half_rows = self.layout.half_rows();
        // Colunas da origem de cada coluna do encaixe (iguais em toda linha).
        let columns: Vec<(Tap, Tap)> = (0..fit.width)
            .map(|i| {
                let u = Self::source_pos(fit.x + i, fit.x, sx);
                (taps(u, w), taps(Self::chroma_pos(u), chw))
            })
            .collect();
        let rows: Vec<(Tap, Tap)> = (0..fit.height)
            .map(|i| {
                let v = Self::source_pos(fit.y + i, fit.y, sy);
                let cv = if half_rows { Self::chroma_pos(v) } else { v };
                (taps(v, h), taps(cv, chh))
            })
            .collect();
        let mut out = vec![0u8; cw * ch * 4];
        out.par_chunks_mut(cw * 4)
            .enumerate()
            .for_each(|(dy, line)| {
                for px in line.chunks_exact_mut(4) {
                    px[3] = 255;
                }
                let Some(&(ly, cy)) = (dy as u32)
                    .checked_sub(fit.y)
                    .and_then(|r| rows.get(r as usize))
                else {
                    return;
                };
                let start = fit.x as usize * 4;
                let Some(inside) = line.get_mut(start..start + fit.width as usize * 4) else {
                    return;
                };
                for (px, &(lx, cx)) in inside.chunks_exact_mut(4).zip(&columns) {
                    let l = |x, y| f32::from(self.shown_luma(x, y));
                    let y = lerp2(
                        l(lx.0, ly.0),
                        l(lx.1, ly.0),
                        l(lx.0, ly.1),
                        l(lx.1, ly.1),
                        lx.2,
                        ly.2,
                    );
                    let c00 = self.shown_chroma(cx.0, cy.0);
                    let c10 = self.shown_chroma(cx.1, cy.0);
                    let c01 = self.shown_chroma(cx.0, cy.1);
                    let c11 = self.shown_chroma(cx.1, cy.1);
                    let c = |k: usize| {
                        lerp2(
                            f32::from(c00[k]),
                            f32::from(c10[k]),
                            f32::from(c01[k]),
                            f32::from(c11[k]),
                            cx.2,
                            cy.2,
                        )
                    };
                    let rgb = conv.rgb(y, c(0), c(1));
                    px[..3].copy_from_slice(&rgb);
                }
            });
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// Quadro com cada plano preenchido por `fill(plano, coluna, linha)`.
    fn frame(
        layout: SourceLayout,
        (w, h): (u32, u32),
        canvas: (u32, u32),
        fit: Fit,
        range: YuvRange,
        fill: impl Fn(usize, usize, usize) -> u8,
    ) -> SourceYuv {
        let mut data = Vec::new();
        let mut planes = Vec::new();
        for i in 0..layout.planes() {
            let (row, rows) = layout.plane_size(i, w, h).expect("plano");
            let stride = row + 3; // sobra no fim da linha, como nos decodificadores
            planes.push(SourcePlane {
                offset: data.len(),
                stride,
            });
            for y in 0..rows {
                for x in 0..stride {
                    data.push(if x < row { fill(i, x, y) } else { 0xEE });
                }
            }
        }
        let bytes: SharedBytes = Arc::new(data);
        SourceYuv::new(
            layout,
            (w, h),
            YuvMatrix::Bt709,
            range,
            planes,
            bytes,
            canvas,
            fit,
        )
        .expect("quadro válido")
    }

    /// Y, U e V iguais em todo o quadro.
    fn flat(layout: SourceLayout, y: u8, u: u8, v: u8) -> impl Fn(usize, usize, usize) -> u8 {
        move |plane, x, _| match (layout, plane) {
            (SourceLayout::Nv12 | SourceLayout::I420, 0) => y,
            (SourceLayout::Nv12, _) => [u, v][x % 2],
            (SourceLayout::I420, 1) => u,
            (SourceLayout::I420, _) => v,
            (SourceLayout::Uyvy, _) => [u, y, v, y][x % 4],
            (SourceLayout::Yuy2, _) => [y, u, y, v][x % 4],
        }
    }

    const ALL: [SourceLayout; 4] = [
        SourceLayout::Nv12,
        SourceLayout::I420,
        SourceLayout::Uyvy,
        SourceLayout::Yuy2,
    ];

    #[test]
    fn limits_and_primaries() {
        let c = ToRgb::new(YuvMatrix::Bt709, YuvRange::Limited);
        assert_eq!(c.rgb(235.0, 128.0, 128.0), [255, 255, 255]);
        assert_eq!(c.rgb(16.0, 128.0, 128.0), [0, 0, 0]);
        // O vermelho que `yuv` gera em BT.709 (Y 63, U 102, V 240) volta.
        let red = c.rgb(63.0, 102.0, 240.0);
        assert!(red[0] >= 253 && red[1] <= 2 && red[2] <= 2, "{red:?}");
        let full = ToRgb::new(YuvMatrix::Bt601, YuvRange::Full);
        assert_eq!(full.rgb(255.0, 128.0, 128.0), [255, 255, 255]);
        assert_eq!(full.rgb(0.0, 128.0, 128.0), [0, 0, 0]);
    }

    #[test]
    fn every_layout_converts_a_flat_frame() {
        for layout in ALL {
            let f = frame(
                layout,
                (6, 4),
                (6, 4),
                Fit::full((6, 4)),
                YuvRange::Limited,
                flat(layout, 63, 102, 240),
            );
            let rgba = f.to_rgba();
            assert_eq!(rgba.len(), 6 * 4 * 4);
            for px in rgba.chunks_exact(4) {
                assert!(
                    px[0] >= 253 && px[1] <= 2 && px[2] <= 2,
                    "{layout:?}: {px:?}"
                );
                assert_eq!(px[3], 255);
            }
        }
    }

    #[test]
    fn samples_come_from_the_right_bytes() {
        // Y = coluna × 10 + linha; U = 100 + coluna da amostra; V = 200 + linha.
        for layout in ALL {
            let (w, h) = (6u32, 4u32);
            let fill = |plane: usize, x: usize, y: usize| -> u8 {
                let v = match (layout, plane) {
                    (SourceLayout::Nv12 | SourceLayout::I420, 0) => x * 10 + y,
                    (SourceLayout::Nv12, _) => [100 + x / 2, 200 + y][x % 2],
                    (SourceLayout::I420, 1) => 100 + x,
                    (SourceLayout::I420, _) => 200 + y,
                    (SourceLayout::Uyvy, _) => match x % 4 {
                        0 => 100 + x / 4,
                        2 => 200 + y,
                        _ => (x / 2) * 10 + y,
                    },
                    (SourceLayout::Yuy2, _) => match x % 4 {
                        0 | 2 => (x / 2) * 10 + y,
                        1 => 100 + x / 4,
                        _ => 200 + y,
                    },
                };
                v as u8
            };
            let f = frame(
                layout,
                (w, h),
                (w, h),
                Fit::full((w, h)),
                YuvRange::Full,
                fill,
            );
            for y in 0..h as usize {
                for x in 0..w as usize {
                    assert_eq!(
                        usize::from(f.luma(x, y)),
                        x * 10 + y,
                        "{layout:?} Y ({x}, {y})"
                    );
                }
            }
            let (cw, chh) = layout.chroma_size(w, h);
            for y in 0..chh as usize {
                for x in 0..cw as usize {
                    assert_eq!(
                        f.chroma(x, y),
                        [(100 + x) as u8, (200 + y) as u8],
                        "{layout:?} UV ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn letterbox_is_black_and_scaling_keeps_flat_colour() {
        // 4:3 (8×6) num quadro 16:9 (32×18): tarjas dos lados.
        let fit = Fit::inside(8, 6, (1, 1), (32, 18));
        assert_eq!(
            fit,
            Fit {
                x: 4,
                y: 0,
                width: 24,
                height: 18
            }
        );
        let f = frame(
            SourceLayout::Nv12,
            (8, 6),
            (32, 18),
            fit,
            YuvRange::Limited,
            flat(SourceLayout::Nv12, 235, 128, 128),
        );
        let rgba = f.to_rgba();
        let px = |x: usize, y: usize| &rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4];
        assert_eq!(px(0, 9), [0, 0, 0, 255], "tarja");
        assert_eq!(px(31, 0), [0, 0, 0, 255], "tarja");
        assert_eq!(px(4, 0), [255, 255, 255, 255], "imagem");
        assert_eq!(px(27, 17), [255, 255, 255, 255], "imagem");
    }

    #[test]
    fn upscale_interpolates_between_samples() {
        // Y 16 na coluna 0 e 235 na 1, ampliado 4×: rampa entre os dois.
        let f = frame(
            SourceLayout::I420,
            (2, 2),
            (8, 8),
            Fit::full((8, 8)),
            YuvRange::Limited,
            |plane, x, _| match plane {
                0 => [16, 235][x],
                _ => 128,
            },
        );
        let rgba = f.to_rgba();
        let row: Vec<u8> = (0..8).map(|x| rgba[x * 4]).collect();
        assert_eq!(row[0], 0);
        assert_eq!(row[1], 0, "borda repete");
        assert!(row.windows(2).all(|p| p[0] <= p[1]), "rampa: {row:?}");
        assert_eq!(row[7], 255);
        assert!(row[3] > 60 && row[4] < 200, "meio: {row:?}");
    }

    #[test]
    fn fit_matches_videoscale_cases() {
        assert_eq!(
            Fit::inside(1920, 1080, (1, 1), (1920, 1080)),
            Fit::full((1920, 1080))
        );
        assert_eq!(
            Fit::inside(1280, 720, (1, 1), (1920, 1080)),
            Fit::full((1920, 1080))
        );
        // SD com pixel 10:11 (exibe 654,5×480) num projeto 1080p: tarjas
        // dos lados.
        let sd = Fit::inside(720, 480, (10, 11), (1920, 1080));
        assert_eq!(
            sd,
            Fit {
                x: 224,
                y: 0,
                width: 1472,
                height: 1080
            }
        );
        // Vertical 9:16 num quadro deitado.
        let tall = Fit::inside(1080, 1920, (1, 1), (1920, 1080));
        assert_eq!((tall.width, tall.height), (606, 1080));
    }

    #[test]
    fn interlaced_frame_shows_one_field_and_rebuilds_the_other() {
        // Linhas pares (campo de cima) claras, ímpares escuras; a cor também
        // alterna por linha do plano de cor.
        for layout in ALL {
            let f = frame(
                layout,
                (4, 6),
                (4, 6),
                Fit::full((4, 6)),
                YuvRange::Full,
                move |plane, x, y| {
                    let even = y % 2 == 0;
                    match (layout, plane) {
                        (SourceLayout::Nv12 | SourceLayout::I420, 0) => {
                            if even {
                                200
                            } else {
                                40
                            }
                        }
                        (SourceLayout::Uyvy, _) if x % 2 == 1 => {
                            if even {
                                200
                            } else {
                                40
                            }
                        }
                        (SourceLayout::Yuy2, _) if x % 2 == 0 => {
                            if even {
                                200
                            } else {
                                40
                            }
                        }
                        _ => {
                            if even {
                                150
                            } else {
                                100
                            }
                        }
                    }
                },
            );
            assert_eq!(f.field(), None);
            assert_eq!(
                (f.shown_luma(0, 0), f.shown_luma(0, 1)),
                (200, 40),
                "{layout:?}"
            );
            let top = f.clone().with_field(Some(Field::Top));
            let bottom = f.clone().with_field(Some(Field::Bottom));
            assert!(Arc::ptr_eq(top.bytes(), f.bytes()), "divide os bytes");
            let rows = layout.chroma_size(4, 6).1 as usize;
            for y in 0..6 {
                assert_eq!(top.shown_luma(1, y), 200, "{layout:?} cima, linha {y}");
                assert_eq!(bottom.shown_luma(1, y), 40, "{layout:?} baixo, linha {y}");
            }
            for y in 0..rows {
                assert_eq!(
                    top.shown_chroma(0, y),
                    [150, 150],
                    "{layout:?} cor de cima {y}"
                );
                assert_eq!(
                    bottom.shown_chroma(0, y),
                    [100, 100],
                    "{layout:?} cor de baixo {y}"
                );
            }
            // Na imagem inteira, um campo só: nenhuma linha escura com o de cima.
            let rgba = top.to_rgba();
            let first = rgba.get(..4).map(<[u8]>::to_vec);
            assert!(
                rgba.chunks_exact(4).all(|p| Some(p.to_vec()) == first),
                "{layout:?}"
            );
        }
        // Média arredondada para cima, e as bordas repetem a vizinha.
        assert_eq!(Field::rows_for(Some(Field::Top), 3, 6), (2, 4));
        assert_eq!(Field::rows_for(Some(Field::Top), 5, 6), (4, 4));
        assert_eq!(Field::rows_for(Some(Field::Bottom), 0, 6), (1, 1));
        assert_eq!(Field::rows_for(Some(Field::Bottom), 3, 6), (3, 3));
        assert_eq!(Field::rows_for(None, 3, 6), (3, 3));
        assert_eq!(mean(10, 13), 12);
        assert_eq!(Field::Top.other(), Field::Bottom);
    }

    #[test]
    fn rejects_short_data() {
        let bytes: SharedBytes = Arc::new(vec![0u8; 10]);
        let made = SourceYuv::new(
            SourceLayout::Nv12,
            (4, 4),
            YuvMatrix::Bt709,
            YuvRange::Limited,
            vec![
                SourcePlane {
                    offset: 0,
                    stride: 4,
                },
                SourcePlane {
                    offset: 16,
                    stride: 4,
                },
            ],
            bytes,
            (4, 4),
            Fit::full((4, 4)),
        );
        assert!(made.is_err());
    }
}
