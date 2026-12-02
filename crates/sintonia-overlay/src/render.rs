//! Desenho de um modelo do Composer num quadro RGBA transparente.
//!
//! Cada camada é desenhada no seu próprio retângulo (com cache) e depois
//! composta no quadro com a animação do momento (fade, deslizar, wipe, escala).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use chrono::{DateTime, Local};
use sintonia_core::VideoFrame;
use sintonia_core::overlay::{
    Animation, LayerKind, OverlayLayer, OverlayModel, Rgba, ScrollDirection, Shape, TextAlign,
    fill_fields,
};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, IntRect, IntSize, Paint, Path as SkPath, PathBuilder,
    Pixmap, PixmapPaint, Rect, Transform,
};

use crate::fonts::Fonts;

/// Momento da animação de um grafismo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// Entrando, há quanto tempo.
    In(Duration),
    /// Parado no ar.
    Hold,
    /// Saindo, há quanto tempo.
    Out(Duration),
}

/// Tempo total da entrada (maior atraso + duração entre as camadas).
pub fn in_duration(model: &OverlayModel) -> Duration {
    let ms = model
        .layers
        .iter()
        .filter(|l| l.visible)
        .map(|l| {
            let anim = if l.anim_in == Animation::None {
                0
            } else {
                l.anim_ms
            };
            l.delay_ms.saturating_add(anim)
        })
        .max()
        .unwrap_or(0);
    Duration::from_millis(u64::from(ms))
}

/// Tempo total da saída (todas as camadas saem juntas).
pub fn out_duration(model: &OverlayModel) -> Duration {
    let ms = model
        .layers
        .iter()
        .filter(|l| l.visible && l.anim_out != Animation::None)
        .map(|l| l.anim_ms)
        .max()
        .unwrap_or(0);
    Duration::from_millis(u64::from(ms))
}

/// O modelo tem letreiro (texto rolando): precisa redesenhar todo quadro.
pub fn has_motion(model: &OverlayModel) -> bool {
    model
        .layers
        .iter()
        .any(|l| l.visible && l.kind == LayerKind::Text && l.scroll != ScrollDirection::Static)
}

/// Textos dos relógios do modelo agora (muda → precisa redesenhar).
pub fn clock_key(model: &OverlayModel, now: &DateTime<Local>) -> String {
    let mut key = String::new();
    for l in &model.layers {
        if l.visible && l.kind == LayerKind::Clock {
            key.push_str(&clock_text(&l.clock_format, now));
            key.push('\u{1f}');
        }
    }
    key
}

/// Hora formatada (`%H:%M`...). Formato inválido não derruba nada: vira "--:--".
pub fn clock_text(format: &str, now: &DateTime<Local>) -> String {
    let mut out = String::new();
    if write!(out, "{}", now.format(format)).is_err() {
        return "--:--".into();
    }
    out
}

/// Desenha modelos num tamanho de quadro fixo.
pub struct Renderer {
    width: u32,
    height: u32,
    images: HashMap<PathBuf, Option<Arc<Pixmap>>>,
    layers: HashMap<u64, Arc<Pixmap>>,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// Camadas em cache antes de esvaziar (textos mudando o tempo todo, relógio...).
const MAX_CACHED_LAYERS: usize = 96;

impl Renderer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.max(2),
            height: height.max(2),
            images: HashMap::new(),
            layers: HashMap::new(),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Esquece imagens já carregadas (o arquivo mudou no disco).
    pub fn forget_images(&mut self) {
        self.images.clear();
        self.layers.clear();
    }

    /// Desenha o modelo e devolve o quadro RGBA (alfa não pré-multiplicado).
    pub fn render_frame(
        &mut self,
        model: &OverlayModel,
        values: &HashMap<String, String>,
        phase: Phase,
        elapsed: Duration,
        now: &DateTime<Local>,
    ) -> VideoFrame {
        let pixmap = self.render(model, values, phase, elapsed, now);
        to_frame(pixmap, self.width, self.height)
    }

    /// Desenha o modelo num `Pixmap` (pré-multiplicado).
    pub fn render(
        &mut self,
        model: &OverlayModel,
        values: &HashMap<String, String>,
        phase: Phase,
        elapsed: Duration,
        now: &DateTime<Local>,
    ) -> Option<Pixmap> {
        let mut frame = Pixmap::new(self.width, self.height)?;
        if self.layers.len() > MAX_CACHED_LAYERS {
            self.layers.clear();
        }
        for layer in model.layers.iter().filter(|l| l.visible) {
            let (anim, p) = progress(layer, phase);
            if p <= 0.0 {
                continue;
            }
            let geo = self.geometry(layer);
            let Some(content) = self.layer_content(layer, values, &geo, elapsed, now) else {
                continue;
            };
            composite(&mut frame, &content, layer, &geo, anim, p, self.size());
        }
        Some(frame)
    }

    fn geometry(&self, layer: &OverlayLayer) -> Geometry {
        let (w, h) = (self.width as f32, self.height as f32);
        let x = (layer.x / 100.0 * w).round();
        let y = (layer.y / 100.0 * h).round();
        let bw = (layer.width / 100.0 * w).round().clamp(1.0, 4.0 * w);
        let bh = (layer.height / 100.0 * h).round().clamp(1.0, 4.0 * h);
        Geometry {
            x,
            y,
            w: bw as u32,
            h: bh as u32,
            frame_h: h,
        }
    }

    /// Conteúdo da camada no tamanho do seu retângulo (do cache, se der).
    fn layer_content(
        &mut self,
        layer: &OverlayLayer,
        values: &HashMap<String, String>,
        geo: &Geometry,
        elapsed: Duration,
        now: &DateTime<Local>,
    ) -> Option<Arc<Pixmap>> {
        let text = match layer.kind {
            LayerKind::Text => fill_fields(&layer.text, values),
            LayerKind::Clock => clock_text(&layer.clock_format, now),
            LayerKind::Box | LayerKind::Image => String::new(),
        };
        let image = match layer.kind {
            LayerKind::Image => layer
                .image
                .as_ref()
                .map(|p| PathBuf::from(fill_fields(&p.to_string_lossy(), values))),
            _ => None,
        };
        let scrolling = layer.kind == LayerKind::Text && layer.scroll != ScrollDirection::Static;
        if scrolling {
            return self.scroll_window(layer, &text, geo, elapsed);
        }
        let key = content_key(layer, &text, image.as_deref(), geo, "conteudo");
        if let Some(hit) = self.layers.get(&key) {
            return Some(Arc::clone(hit));
        }
        let mut pix = Pixmap::new(geo.w, geo.h)?;
        let px = layer.font_size / 100.0 * geo.frame_h;
        let radius = layer.radius / 100.0 * geo.frame_h;
        match layer.kind {
            LayerKind::Box => fill_shape(&mut pix, layer.shape, radius, layer.fill),
            LayerKind::Text | LayerKind::Clock => {
                fill_shape(&mut pix, layer.shape, radius, layer.fill);
                if let Some(fonts) = Fonts::get() {
                    let pad = if layer.fill.is_some() { px * 0.45 } else { 0.0 };
                    draw_text(
                        &mut pix,
                        fonts.font(layer.font, layer.bold),
                        px,
                        &text,
                        layer.color,
                        layer.align,
                        pad,
                    );
                }
            }
            LayerKind::Image => {
                fill_shape(&mut pix, layer.shape, radius, layer.fill);
                if let Some(img) = image.as_deref().and_then(|p| self.image(p)) {
                    draw_contained(&mut pix, &img);
                }
            }
        }
        let pix = Arc::new(pix);
        self.layers.insert(key, Arc::clone(&pix));
        Some(pix)
    }

    /// Letreiro: a faixa de texto (em cache) passando pela janela da camada.
    fn scroll_window(
        &mut self,
        layer: &OverlayLayer,
        text: &str,
        geo: &Geometry,
        elapsed: Duration,
    ) -> Option<Arc<Pixmap>> {
        let fonts = Fonts::get()?;
        let font = fonts.font(layer.font, layer.bold);
        let px = layer.font_size / 100.0 * geo.frame_h;
        let key = content_key(layer, text, None, geo, "faixa");
        let strip = match self.layers.get(&key) {
            Some(s) => Arc::clone(s),
            None => {
                let text_w = line_width(font, px, text).ceil();
                let gap = layer.scroll_gap.max(0.0).round();
                let strip_w = (text_w + gap).max(1.0) as u32;
                let mut strip = Pixmap::new(strip_w, geo.h)?;
                draw_text(
                    &mut strip,
                    font,
                    px,
                    text,
                    layer.color,
                    TextAlign::Left,
                    0.0,
                );
                let strip = Arc::new(strip);
                self.layers.insert(key, Arc::clone(&strip));
                strip
            }
        };
        let mut win = Pixmap::new(geo.w, geo.h)?;
        let radius = layer.radius / 100.0 * geo.frame_h;
        fill_shape(&mut win, layer.shape, radius, layer.fill);
        let sw = strip.width() as f32;
        let bw = geo.w as f32;
        let travel = layer.scroll_speed.max(1.0) * elapsed.as_secs_f32();
        let paint = PixmapPaint::default();
        // Cópias da faixa que já entraram e ainda estão visíveis.
        let first = (((travel - bw - sw) / sw).floor()).max(0.0) as u32;
        for n in first..first + 2 + (bw / sw).ceil() as u32 {
            let x = match layer.scroll {
                ScrollDirection::LeftToRight => -sw + travel - n as f32 * sw,
                _ => bw - travel + n as f32 * sw,
            };
            if x >= bw || x + sw <= 0.0 {
                continue;
            }
            win.draw_pixmap(
                x.round() as i32,
                0,
                Pixmap::as_ref(&strip),
                &paint,
                Transform::identity(),
                None,
            );
        }
        Some(Arc::new(win))
    }

    fn image(&mut self, path: &Path) -> Option<Arc<Pixmap>> {
        if let Some(hit) = self.images.get(path) {
            return hit.clone();
        }
        let loaded = load_image(path).map(Arc::new);
        if loaded.is_none() {
            tracing::warn!(arquivo = %path.display(), "imagem do overlay não pôde ser aberta");
        }
        self.images.insert(path.to_path_buf(), loaded.clone());
        loaded
    }
}

#[derive(Debug, Clone, Copy)]
struct Geometry {
    x: f32,
    y: f32,
    w: u32,
    h: u32,
    frame_h: f32,
}

fn content_key(
    layer: &OverlayLayer,
    text: &str,
    image: Option<&Path>,
    geo: &Geometry,
    what: &str,
) -> u64 {
    let mut h = DefaultHasher::new();
    what.hash(&mut h);
    layer.kind.hash(&mut h);
    text.hash(&mut h);
    image.hash(&mut h);
    layer.font.hash(&mut h);
    layer.font_size.to_bits().hash(&mut h);
    layer.bold.hash(&mut h);
    layer.color.hash(&mut h);
    layer.align.hash(&mut h);
    layer.fill.hash(&mut h);
    layer.shape.hash(&mut h);
    layer.radius.to_bits().hash(&mut h);
    layer.scroll_gap.to_bits().hash(&mut h);
    (geo.w, geo.h, geo.frame_h.to_bits()).hash(&mut h);
    h.finish()
}

fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Animação em curso e quanto da camada aparece (0 = nada, 1 = inteira).
fn progress(layer: &OverlayLayer, phase: Phase) -> (Animation, f32) {
    let ms = layer.anim_ms as f32;
    match phase {
        Phase::Hold => (layer.anim_in, 1.0),
        Phase::In(el) => {
            let t = el.as_secs_f32() * 1000.0 - layer.delay_ms as f32;
            if t < 0.0 {
                (layer.anim_in, 0.0)
            } else if layer.anim_in == Animation::None || ms <= 0.0 {
                (Animation::None, 1.0)
            } else {
                (layer.anim_in, ease_out(t / ms))
            }
        }
        Phase::Out(el) => {
            let t = el.as_secs_f32() * 1000.0;
            if layer.anim_out == Animation::None || ms <= 0.0 {
                (Animation::None, if t > 0.0 { 0.0 } else { 1.0 })
            } else {
                (layer.anim_out, 1.0 - ease_in(t / ms))
            }
        }
    }
}

/// Compõe a camada no quadro com a animação no ponto `p`.
fn composite(
    frame: &mut Pixmap,
    content: &Pixmap,
    layer: &OverlayLayer,
    geo: &Geometry,
    anim: Animation,
    p: f32,
    (fw, fh): (u32, u32),
) {
    let (fw, fh) = (fw as f32, fh as f32);
    let (bw, bh) = (geo.w as f32, geo.h as f32);
    let mut opacity = layer.opacity.clamp(0.0, 1.0);
    let (mut dx, mut dy, mut scale) = (0.0f32, 0.0f32, 1.0f32);
    let mut crop = None;
    match anim {
        Animation::None => {}
        Animation::Fade => opacity *= p,
        Animation::SlideLeft => dx = -(1.0 - p) * (geo.x + bw),
        Animation::SlideRight => dx = (1.0 - p) * (fw - geo.x),
        Animation::SlideUp => dy = (1.0 - p) * (fh - geo.y),
        Animation::SlideDown => dy = -(1.0 - p) * (geo.y + bh),
        Animation::Wipe => crop = Some(((bw * p).round() as u32).min(geo.w)),
        Animation::Scale => {
            scale = 0.6 + 0.4 * p;
            opacity *= p;
        }
    }
    if opacity <= 0.0 {
        return;
    }
    let cropped;
    let src = match crop {
        Some(0) => return,
        Some(cw) if cw < geo.w => {
            let Some(c) = IntRect::from_xywh(0, 0, cw, geo.h).and_then(|r| content.clone_rect(r))
            else {
                return;
            };
            cropped = c;
            &cropped
        }
        _ => content,
    };
    let (tx, ty) = (
        geo.x + dx + bw * (1.0 - scale) / 2.0,
        geo.y + dy + bh * (1.0 - scale) / 2.0,
    );
    let exact = scale == 1.0 && tx.fract() == 0.0 && ty.fract() == 0.0;
    let paint = PixmapPaint {
        opacity,
        blend_mode: BlendMode::SourceOver,
        quality: if exact {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        },
    };
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, tx, ty);
    frame.draw_pixmap(0, 0, src.as_ref(), &paint, transform, None);
}

/// Preenche o retângulo todo com a forma (retângulo, arredondado ou elipse).
fn fill_shape(pix: &mut Pixmap, shape: Shape, radius: f32, fill: Option<Rgba>) {
    let Some([r, g, b, a]) = fill else { return };
    if a == 0 {
        return;
    }
    let (w, h) = (pix.width() as f32, pix.height() as f32);
    let Some(path) = shape_path(shape, radius, w, h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    pix.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn shape_path(shape: Shape, radius: f32, w: f32, h: f32) -> Option<SkPath> {
    let rect = Rect::from_xywh(0.0, 0.0, w, h)?;
    let r = match shape {
        Shape::Ellipse => return PathBuilder::from_oval(rect),
        Shape::Rounded if radius <= 0.0 => w.min(h) * 0.2,
        _ => radius,
    }
    .min(w / 2.0)
    .min(h / 2.0);
    if r <= 0.5 {
        return Some(PathBuilder::from_rect(rect));
    }
    // Retângulo arredondado com curvas cúbicas (k ≈ 0,5523 aproxima o círculo).
    let k = r * (1.0 - 0.552_284_8);
    let mut pb = PathBuilder::new();
    pb.move_to(r, 0.0);
    pb.line_to(w - r, 0.0);
    pb.cubic_to(w - k, 0.0, w, k, w, r);
    pb.line_to(w, h - r);
    pb.cubic_to(w, h - k, w - k, h, w - r, h);
    pb.line_to(r, h);
    pb.cubic_to(k, h, 0.0, h - k, 0.0, h - r);
    pb.line_to(0.0, r);
    pb.cubic_to(0.0, k, k, 0.0, r, 0.0);
    pb.close();
    pb.finish()
}

/// Largura de uma linha de texto em pixels.
fn line_width(font: &FontVec, px: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px));
    let mut w = 0.0;
    let mut prev = None;
    for c in text.chars() {
        let id = scaled.glyph_id(c);
        if let Some(p) = prev {
            w += scaled.kern(p, id);
        }
        w += scaled.h_advance(id);
        prev = Some(id);
    }
    w
}

/// Escreve `text` (uma ou mais linhas) centralizado na vertical; se não couber
/// na largura, a fonte diminui (até 40%) em vez de cortar o nome de alguém.
fn draw_text(
    pix: &mut Pixmap,
    font: &FontVec,
    px: f32,
    text: &str,
    color: Rgba,
    align: TextAlign,
    pad: f32,
) {
    if text.trim().is_empty() || px <= 0.5 {
        return;
    }
    let (w, h) = (pix.width() as f32, pix.height() as f32);
    let lines: Vec<&str> = text.lines().collect();
    let avail = (w - 2.0 * pad).max(1.0);
    let widest = lines
        .iter()
        .map(|l| line_width(font, px, l))
        .fold(0.0f32, f32::max);
    let px = if widest > avail {
        px * (avail / widest).max(0.4)
    } else {
        px
    };
    let scaled = font.as_scaled(PxScale::from(px));
    let line_h = scaled.height() + scaled.line_gap();
    let total = scaled.height() + line_h * (lines.len().saturating_sub(1)) as f32;
    let mut baseline = (h - total) / 2.0 + scaled.ascent();
    let (pw, ph) = (pix.width(), pix.height());
    let data = pix.data_mut();
    for line in lines {
        let lw = line_width(font, px, line);
        let mut x = match align {
            TextAlign::Left => pad,
            TextAlign::Center => (w - lw) / 2.0,
            TextAlign::Right => w - pad - lw,
        };
        let mut prev = None;
        for c in line.chars() {
            let id = scaled.glyph_id(c);
            if let Some(p) = prev {
                x += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(px, point(x, baseline));
            x += scaled.h_advance(id);
            prev = Some(id);
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cov| {
                let px_x = b.min.x as i32 + gx as i32;
                let px_y = b.min.y as i32 + gy as i32;
                blend_pixel(data, pw, ph, px_x, px_y, color, cov);
            });
        }
        baseline += line_h;
    }
}

/// "Source over" de uma cor com cobertura `cov` num buffer pré-multiplicado.
fn blend_pixel(data: &mut [u8], w: u32, h: u32, x: i32, y: i32, color: Rgba, cov: f32) {
    if x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
        return;
    }
    let sa = f32::from(color[3]) / 255.0 * cov.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return;
    }
    let i = (y as usize * w as usize + x as usize) * 4;
    let Some(px) = data.get_mut(i..i + 4) else {
        return;
    };
    let inv = 1.0 - sa;
    for c in 0..3 {
        px[c] = (f32::from(color[c]) * sa + f32::from(px[c]) * inv)
            .round()
            .min(255.0) as u8;
    }
    px[3] = (255.0 * sa + f32::from(px[3]) * inv).round().min(255.0) as u8;
}

/// Imagem inteira dentro do retângulo, centralizada, mantendo a proporção.
fn draw_contained(pix: &mut Pixmap, img: &Pixmap) {
    let (w, h) = (pix.width() as f32, pix.height() as f32);
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let s = (w / iw).min(h / ih);
    let (dx, dy) = ((w - iw * s) / 2.0, (h - ih * s) / 2.0);
    let paint = PixmapPaint {
        quality: FilterQuality::Bicubic,
        ..PixmapPaint::default()
    };
    pix.draw_pixmap(
        0,
        0,
        img.as_ref(),
        &paint,
        Transform::from_row(s, 0.0, 0.0, s, dx, dy),
        None,
    );
}

fn load_image(path: &Path) -> Option<Pixmap> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut data = img.into_raw();
    for px in data.chunks_exact_mut(4) {
        let a = u16::from(px[3]);
        for c in &mut px[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(w, h)?)
}

/// `Pixmap` pré-multiplicado → quadro RGBA com alfa direto (o que o mixer espera).
fn to_frame(pixmap: Option<Pixmap>, width: u32, height: u32) -> VideoFrame {
    let Some(pixmap) = pixmap else {
        return VideoFrame::solid(width, height, [0, 0, 0, 0]);
    };
    let (w, h) = (pixmap.width(), pixmap.height());
    let mut data = pixmap.take();
    for px in data.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 || a == 255 {
            continue;
        }
        let a = u16::from(a);
        for c in &mut px[..3] {
            *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
        }
    }
    VideoFrame::new(w, h, data).unwrap_or_else(|_| VideoFrame::solid(w, h, [0, 0, 0, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::OverlaySettings;

    fn now() -> DateTime<Local> {
        Local::now()
    }

    fn values() -> HashMap<String, String> {
        let mut v = HashMap::new();
        v.insert("nome".to_owned(), "Ana Ribeiro".to_owned());
        v.insert("cargo".to_owned(), "Secretária de Saúde".to_owned());
        v
    }

    fn lower_third() -> OverlayModel {
        OverlaySettings::default().models.remove(0)
    }

    #[test]
    fn hold_draws_boxes_and_text_and_keeps_rest_transparent() {
        let mut r = Renderer::new(320, 180);
        let model = lower_third();
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        // Canto de cima: transparente.
        assert_eq!(f.pixel(2, 2), Some([0, 0, 0, 0]));
        // Faixa vermelha (x 6–7%, y 70–85%).
        let [rr, g, b, a] = f.pixel(20, 140).expect("pixel");
        assert!(rr > 200 && g < 80 && b < 80 && a == 255, "{rr} {g} {b} {a}");
        // Fundo claro com texto escuro em algum lugar da linha do nome.
        let row: Vec<[u8; 4]> = (30..150).filter_map(|x| f.pixel(x, 135)).collect();
        assert!(row.iter().any(|p| p[0] < 100), "o nome deve aparecer");
        assert!(
            row.iter().any(|p| p[0] > 200),
            "o fundo claro deve aparecer"
        );
    }

    #[test]
    fn animation_in_starts_empty_and_out_ends_empty() {
        let mut r = Renderer::new(160, 90);
        let model = lower_third();
        let empty = |f: &VideoFrame| f.data().chunks_exact(4).all(|p| p[3] == 0);
        let start = r.render_frame(
            &model,
            &values(),
            Phase::In(Duration::ZERO),
            Duration::ZERO,
            &now(),
        );
        assert!(empty(&start));
        let end = r.render_frame(
            &model,
            &values(),
            Phase::Out(out_duration(&model)),
            Duration::ZERO,
            &now(),
        );
        assert!(empty(&end));
        let mid = r.render_frame(
            &model,
            &values(),
            Phase::In(in_duration(&model) / 2),
            Duration::ZERO,
            &now(),
        );
        assert!(!empty(&mid));
        assert_eq!(in_duration(&model), Duration::from_millis(650));
        assert_eq!(out_duration(&model), Duration::from_millis(400));
    }

    #[test]
    fn clock_and_scroll_and_bad_format() {
        let model = OverlaySettings::default().models.remove(1);
        let key = clock_key(&model, &now());
        assert_eq!(key.chars().filter(|c| *c == ':').count(), 1, "{key}");
        assert_eq!(clock_text("%Q inválido", &now()), "--:--");

        let mut ticker = OverlayModel::default();
        ticker.layers.push(OverlayLayer {
            text: "Manchete importante".into(),
            scroll: ScrollDirection::RightToLeft,
            scroll_speed: 200.0,
            x: 0.0,
            y: 80.0,
            width: 100.0,
            height: 10.0,
            fill: Some([20, 22, 26, 255]),
            ..OverlayLayer::new(1, LayerKind::Text)
        });
        assert!(has_motion(&ticker));
        let mut r = Renderer::new(320, 180);
        let a = r.render_frame(
            &ticker,
            &values(),
            Phase::Hold,
            Duration::from_millis(500),
            &now(),
        );
        let b = r.render_frame(
            &ticker,
            &values(),
            Phase::Hold,
            Duration::from_millis(900),
            &now(),
        );
        assert_ne!(a.data(), b.data(), "o letreiro deve andar");
    }

    #[test]
    fn missing_image_does_not_panic() {
        let mut model = OverlayModel::default();
        model.layers.push(OverlayLayer {
            image: Some(PathBuf::from("/nao/existe/{logo}.png")),
            ..OverlayLayer::new(1, LayerKind::Image)
        });
        let mut r = Renderer::new(64, 36);
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(f.width(), 64);
    }

    #[test]
    fn rounded_and_ellipse_shapes() {
        for shape in Shape::ALL {
            assert!(shape_path(shape, 4.0, 40.0, 20.0).is_some());
        }
    }
}
