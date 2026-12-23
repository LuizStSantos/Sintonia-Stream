//! Ajustes de imagem de cada entrada — cor, chroma/luma key e posição (zoom,
//! mover, girar, recortar, espelhar) — sobre quadros RGBA8, numa passada só e
//! em paralelo por linha. E o [`LookControl`]: a entrada passa cada quadro cru
//! por ele (na thread dela, nunca na do mixer) e publica o quadro já ajustado.
//!
//! Ordem: posição (de onde vem cada pixel) → key (na cor original) → cor →
//! alfa. Onde fica transparente, o RGB vira preto: no Output sozinho aparece
//! preto, numa camada de overlay aparece o que está embaixo.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::Mutex;
use rayon::prelude::*;
use sintonia_core::look::{ColourAdjust, InputLook, KeyMode, KeySettings, Position};
use sintonia_core::{FrameSlot, VideoFrame};

/// Aplica `look` a `src` (devolve uma cópia; `src` não muda).
pub fn apply(src: &VideoFrame, look: &InputLook) -> VideoFrame {
    let (w, h) = (src.width() as usize, src.height() as usize);
    if look.is_neutral() || w == 0 || h == 0 {
        return src.clone();
    }
    let colour = ColourLut::new(&look.colour);
    let keyer = Keyer::new(&look.key);
    let geometry = Geometry::new(&look.position, w, h);
    let opacity = look.colour.opacity.clamp(0.0, 1.0);
    let data = src.data();
    let mut out = vec![0u8; w * h * 4];
    out.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for (x, px) in row.chunks_exact_mut(4).enumerate() {
            let Some(raw) = geometry.sample(data, x, y) else {
                continue; // fora da imagem: transparente
            };
            let (rgb, key_alpha) = keyer.key(raw);
            let a = f32::from(raw[3]) / 255.0 * key_alpha * opacity;
            let a8 = (a * 255.0 + 0.5) as u8;
            if a8 == 0 {
                continue;
            }
            let rgb = colour.apply(rgb);
            px[0] = rgb[0];
            px[1] = rgb[1];
            px[2] = rgb[2];
            px[3] = a8;
        }
    });
    VideoFrame::new(w as u32, h as u32, out).unwrap_or_else(|_| src.clone())
}

/// Cor média num quadrado de lado `2·radius+1` em volta de (`x`, `y`) — o
/// conta-gotas do chroma key.
pub fn sample_color(frame: &VideoFrame, x: u32, y: u32, radius: u32) -> Option<[u8; 3]> {
    let (w, h) = (frame.width(), frame.height());
    if x >= w || y >= h {
        return None;
    }
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for yy in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
        for xx in x.saturating_sub(radius)..=(x + radius).min(w - 1) {
            if let Some(p) = frame.pixel(xx, yy) {
                for (acc, v) in sum.iter_mut().zip(p) {
                    *acc += u64::from(v);
                }
                n += 1;
            }
        }
    }
    (n > 0).then(|| sum.map(|s| (s / n) as u8))
}

/// Cor do fundo para o chroma key automático: a cor mais saturada e mais
/// comum nas bordas do quadro (onde quase sempre está o fundo verde/azul).
pub fn auto_key_color(frame: &VideoFrame) -> Option<[u8; 3]> {
    let (w, h) = (frame.width(), frame.height());
    if w < 4 || h < 4 {
        return None;
    }
    // Amostras nas bordas (8% de cada lado), agrupadas por matiz.
    let mut buckets: [([u64; 3], u64); 12] = [([0; 3], 0); 12];
    let band_x = (w * 8 / 100).max(1);
    let band_y = (h * 8 / 100).max(1);
    let step = ((w.min(h)) / 60).max(1);
    let mut add = |x: u32, y: u32| {
        let Some(p) = frame.pixel(x, y) else { return };
        let (_, cb, cr) = ycbcr(p[0], p[1], p[2]);
        let sat = (cb * cb + cr * cr).sqrt();
        if sat < 0.12 {
            return; // cinza/branco/preto: não é fundo de chroma
        }
        let angle = cr.atan2(cb) + std::f32::consts::PI;
        let i = ((angle / std::f32::consts::TAU) * 12.0) as usize % 12;
        for (acc, v) in buckets[i].0.iter_mut().zip(p) {
            *acc += u64::from(v);
        }
        buckets[i].1 += 1;
    };
    for y in (0..h).step_by(step as usize) {
        for x in (0..w).step_by(step as usize) {
            if x < band_x || x >= w - band_x || y < band_y || y >= h - band_y {
                add(x, y);
            }
        }
    }
    let (sum, n) = buckets.iter().max_by_key(|(_, n)| *n)?;
    (*n >= 8).then(|| sum.map(|s| (s / n) as u8))
}

// ------------------------------------------------------------------ cor

/// Brilho, contraste, gama e ganho por canal viram 3 tabelas de 256 valores;
/// a saturação mistura os canais depois.
struct ColourLut {
    lut: [[u8; 256]; 3],
    saturation: f32,
    identity: bool,
}

impl ColourLut {
    fn new(c: &ColourAdjust) -> Self {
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
    fn apply(&self, rgb: [u8; 3]) -> [u8; 3] {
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
fn ycbcr(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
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

enum Keyer {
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
    fn new(k: &KeySettings) -> Self {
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
    fn key(&self, p: [u8; 4]) -> ([u8; 3], f32) {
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
struct Geometry {
    w: usize,
    h: usize,
    /// Recorte em pixels da imagem de origem: [x0, x1) × [y0, y1).
    crop: (f32, f32, f32, f32),
    mirror: bool,
    /// Sem zoom/mover/girar: cópia direta.
    identity: bool,
    center: (f32, f32),
    sin: f32,
    cos: f32,
    inv_zoom: f32,
}

impl Geometry {
    fn new(p: &Position, w: usize, h: usize) -> Self {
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
    fn sample(&self, data: &[u8], x: usize, y: usize) -> Option<[u8; 4]> {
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

// ------------------------------------------------------------------ controle

/// Último quadro cru de um ramo (principal ou miniatura).
#[derive(Default)]
struct Stream {
    raw: Mutex<Option<Arc<VideoFrame>>>,
    seq: AtomicU64,
}

impl Stream {
    fn store(&self, raw: Arc<VideoFrame>) {
        *self.raw.lock() = Some(raw);
        self.seq.fetch_add(1, Ordering::AcqRel);
    }
}

/// Os ajustes de imagem de uma entrada, compartilhados entre a engine (que
/// muda) e a thread da entrada (que aplica a cada quadro).
#[derive(Default)]
pub struct LookControl {
    look: Mutex<InputLook>,
    version: AtomicU64,
    main: Stream,
    thumb: Stream,
    busy: AtomicBool,
}

impl std::fmt::Debug for LookControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LookControl")
            .field("look", &*self.look.lock())
            .finish_non_exhaustive()
    }
}

impl LookControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn look(&self) -> InputLook {
        *self.look.lock()
    }

    /// Sem ajuste nenhum: o quadro sai como chegou (pode ir em YUV à placa).
    pub fn is_neutral(&self) -> bool {
        self.look.lock().is_neutral()
    }

    /// Quadro cru novo do ramo principal: guarda e devolve o ajustado.
    pub fn main_frame(&self, raw: VideoFrame) -> Arc<VideoFrame> {
        self.process(&self.main, Arc::new(raw))
    }

    /// Quadro cru novo da miniatura: guarda e devolve o ajustado.
    pub fn thumb_frame(&self, raw: VideoFrame) -> Arc<VideoFrame> {
        self.process(&self.thumb, Arc::new(raw))
    }

    /// Último quadro sem ajuste (para o conta-gotas do chroma key).
    pub fn raw_main(&self) -> Option<Arc<VideoFrame>> {
        self.main.raw.lock().clone()
    }

    fn process(&self, stream: &Stream, raw: Arc<VideoFrame>) -> Arc<VideoFrame> {
        stream.store(Arc::clone(&raw));
        loop {
            let version = self.version.load(Ordering::Acquire);
            let look = self.look();
            let out = if look.is_neutral() {
                Arc::clone(&raw)
            } else {
                Arc::new(apply(&raw, &look))
            };
            // Mudou no meio: refaz, para não publicar por cima do redesenho.
            if self.version.load(Ordering::Acquire) == version {
                return out;
            }
        }
    }

    /// Muda os ajustes. O último quadro de cada ramo é redesenhado numa thread
    /// à parte e publicado em `main`/`thumb` — assim uma entrada pausada (ou
    /// uma imagem) mostra a mudança na hora, sem esperar quadro novo.
    pub fn set(
        self: &Arc<Self>,
        look: InputLook,
        main: &Arc<FrameSlot>,
        thumb: Option<&Arc<FrameSlot>>,
    ) {
        *self.look.lock() = look.clamped();
        self.version.fetch_add(1, Ordering::AcqRel);
        if self.busy.swap(true, Ordering::AcqRel) {
            return; // a thread que já está redesenhando pega a versão nova
        }
        let me = Arc::clone(self);
        let main = Arc::clone(main);
        let thumb = thumb.map(Arc::clone);
        let spawned = std::thread::Builder::new()
            .name("sintonia-ajuste".into())
            .spawn(move || {
                loop {
                    let version = me.version.load(Ordering::Acquire);
                    me.redraw(&me.main, &main);
                    if let Some(t) = &thumb {
                        me.redraw(&me.thumb, t);
                    }
                    me.busy.store(false, Ordering::Release);
                    // Mudou de novo enquanto desenhava (e ninguém assumiu)?
                    if me.version.load(Ordering::Acquire) == version
                        || me.busy.swap(true, Ordering::AcqRel)
                    {
                        break;
                    }
                }
            });
        if spawned.is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }

    fn redraw(&self, stream: &Stream, slot: &FrameSlot) {
        let seq = stream.seq.load(Ordering::Acquire);
        let Some(raw) = stream.raw.lock().clone() else {
            return;
        };
        let look = self.look();
        let frame = if look.is_neutral() {
            raw
        } else {
            Arc::new(apply(&raw, &look))
        };
        // Chegou quadro novo enquanto desenhava: ele já saiu com o ajuste novo.
        if stream.seq.load(Ordering::Acquire) == seq {
            slot.publish(frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> VideoFrame {
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&f(x, y));
            }
        }
        VideoFrame::new(w, h, data).expect("quadro")
    }

    fn px(f: &VideoFrame, x: u32, y: u32) -> [u8; 4] {
        f.pixel(x, y).expect("pixel")
    }

    #[test]
    fn neutral_look_keeps_the_frame() {
        let f = frame(8, 4, |x, y| [x as u8 * 20, y as u8 * 50, 7, 255]);
        assert_eq!(apply(&f, &InputLook::default()).data(), f.data());
    }

    #[test]
    fn mirror_and_crop() {
        let f = frame(10, 4, |x, _| [x as u8 * 10, 0, 0, 255]);
        let mut look = InputLook::default();
        look.position.mirror = true;
        let m = apply(&f, &look);
        assert_eq!(px(&m, 0, 0)[0], 90);
        assert_eq!(px(&m, 9, 0)[0], 0);
        let mut look = InputLook::default();
        look.position.crop = [0.2, 0.0, 0.0, 0.5];
        let c = apply(&f, &look);
        assert_eq!(px(&c, 1, 0)[3], 0, "esquerda recortada");
        assert_eq!(px(&c, 5, 0), [50, 0, 0, 255]);
        assert_eq!(px(&c, 5, 3)[3], 0, "embaixo recortado");
    }

    #[test]
    fn zoom_pan_and_rotate() {
        // Metade esquerda vermelha, direita azul.
        let f = frame(40, 20, |x, _| {
            if x < 20 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            }
        });
        let mut look = InputLook::default();
        look.position.zoom = 0.5;
        let z = apply(&f, &look);
        assert_eq!(px(&z, 2, 2)[3], 0, "canto vazio com zoom 50%");
        assert_eq!(px(&z, 12, 10)[0], 255, "vermelho no meio-esquerda");
        assert_eq!(px(&z, 28, 10)[2], 255, "azul no meio-direita");
        // Girar 180° troca os lados.
        let mut look = InputLook::default();
        look.position.rotate = 180.0;
        let r = apply(&f, &look);
        assert_eq!(px(&r, 5, 10)[2], 255);
        assert_eq!(px(&r, 35, 10)[0], 255);
        // PiP no canto de baixo à direita: o canto de cima à esquerda fica vazio.
        let look = InputLook {
            position: Position::picture_in_picture(3),
            ..InputLook::default()
        };
        let p = apply(&f, &look);
        assert_eq!(px(&p, 3, 3)[3], 0);
        assert_eq!(px(&p, 33, 15)[3], 255);
    }

    #[test]
    fn chroma_key_removes_green_and_keeps_the_rest() {
        let green = [0, 177, 64, 255];
        let skin = [224, 172, 140, 255];
        let f = frame(4, 1, |x, _| match x {
            0 => green,
            1 => [0, 120, 45, 255], // verde mais escuro (sombra no fundo)
            2 => skin,
            _ => [40, 40, 40, 255],
        });
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Chroma;
        let k = apply(&f, &look);
        assert_eq!(
            px(&k, 0, 0),
            [0, 0, 0, 0],
            "verde some (e o RGB vira preto)"
        );
        assert!(px(&k, 1, 0)[3] < 128, "sombra do fundo quase some");
        assert_eq!(px(&k, 2, 0)[3], 255, "pele fica");
        assert_eq!(px(&k, 3, 0)[3], 255, "cinza fica");
    }

    #[test]
    fn spill_takes_green_off_the_edges() {
        let greenish = [120, 170, 110, 255];
        let f = frame(1, 1, |_, _| greenish);
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Chroma;
        look.key.tolerance = 0.0;
        look.key.softness = 0.0;
        look.key.spill = 1.0;
        let k = px(&apply(&f, &look), 0, 0);
        assert_eq!(k[3], 255);
        assert!(k[1] < 160, "menos verde: {k:?}");
    }

    #[test]
    fn luma_key_and_colour() {
        let f = frame(3, 1, |x, _| {
            [x as u8 * 120, x as u8 * 120, x as u8 * 120, 255]
        });
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Luma;
        look.key.luma_threshold = 0.2;
        look.key.luma_softness = 0.05;
        let k = apply(&f, &look);
        assert_eq!(px(&k, 0, 0)[3], 0, "preto some");
        assert_eq!(px(&k, 2, 0)[3], 255, "claro fica");

        let f = frame(1, 1, |_, _| [200, 100, 50, 255]);
        let mut look = InputLook::default();
        look.colour.saturation = 0.0;
        let g = px(&apply(&f, &look), 0, 0);
        assert!(g[0] == g[1] && g[1] == g[2], "preto e branco: {g:?}");
        let mut look = InputLook::default();
        look.colour.brightness = 0.2;
        look.colour.opacity = 0.5;
        let b = px(&apply(&f, &look), 0, 0);
        assert!(b[0] > 200 && b[1] > 100, "mais claro: {b:?}");
        assert_eq!(b[3], 128);
    }

    #[test]
    fn auto_color_finds_the_background() {
        // Fundo verde com uma "pessoa" cinza no meio.
        let f = frame(100, 60, |x, y| {
            if (30..70).contains(&x) && (10..60).contains(&y) {
                [128, 128, 128, 255]
            } else {
                [10, 180, 70, 255]
            }
        });
        let c = auto_key_color(&f).expect("cor");
        assert!(c[1] > 150 && c[0] < 40, "{c:?}");
        assert_eq!(sample_color(&f, 50, 30, 2), Some([128, 128, 128]));
    }

    #[test]
    fn control_redraws_the_last_frame_when_the_look_changes() {
        let control = Arc::new(LookControl::new());
        let slot = Arc::new(FrameSlot::new());
        let f = frame(4, 2, |_, _| [200, 50, 50, 255]);
        slot.publish(control.main_frame(f));
        assert_eq!(px(&slot.latest().expect("quadro"), 0, 0)[0], 200);
        let mut look = InputLook::default();
        look.colour.red = 0.0;
        control.set(look, &slot, None);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if slot.latest().is_some_and(|f| px(&f, 0, 0)[0] == 0) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("o quadro não foi redesenhado");
    }
}
