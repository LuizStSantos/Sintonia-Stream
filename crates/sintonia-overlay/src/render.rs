//! Desenho de um modelo do Composer num quadro RGBA transparente.
//!
//! Cada camada é desenhada no seu próprio retângulo (com cache) e depois
//! composta no quadro com a animação do momento (fade, deslizar, wipe, escala).
//! A camada Entrada (vídeo ao vivo de outra entrada) não vai para o cache: é
//! redesenhada a cada quadro a partir de [`InputFeeds`].

use std::collections::HashMap;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont, point};
use chrono::{DateTime, Datelike, Local};
use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, MulDiv, PixelType, ResizeAlg, ResizeOptions, Resizer};
use sintonia_core::VideoFrame;
use sintonia_core::overlay::{
    Animation, FontFamily, LayerKind, OverlayLayer, OverlayModel, Rgba, ScrollDirection, Shape,
    TextAlign, VideoFit, fill_fields,
};
use tiny_skia::{
    BlendMode, FillRule, FilterQuality, IntRect, IntSize, LineJoin, Mask, Paint, Path as SkPath,
    PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};

use crate::feeds::InputFeeds;
use crate::fonts::{Fonts, text_font};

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

/// O modelo tem letreiro (texto rolando) ou vídeo de outra entrada: precisa
/// redesenhar todo quadro.
pub fn has_motion(model: &OverlayModel) -> bool {
    model.has_input_layers() || has_scroll(model)
}

/// O modelo tem letreiro (texto rolando): muda a cada quadro.
pub fn has_scroll(model: &OverlayModel) -> bool {
    model
        .layers
        .iter()
        .any(|l| l.visible && l.kind == LayerKind::Text && l.scroll != ScrollDirection::Static)
}

/// Marca do vídeo das camadas Entrada do modelo (ver [`InputFeeds::stamp`]).
pub fn input_stamp(model: &OverlayModel, feeds: &InputFeeds) -> u64 {
    feeds.stamp(
        model
            .layers
            .iter()
            .filter(|l| l.visible && l.kind == LayerKind::Input)
            .map(|l| l.input),
    )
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
/// Dia da semana e mês saem em português (`%A` "quarta-feira", `%B` "dezembro").
pub fn clock_text(format: &str, now: &DateTime<Local>) -> String {
    let format = nomes_em_portugues(format, now);
    let mut out = String::new();
    if write!(out, "{}", now.format(&format)).is_err() {
        return "--:--".into();
    }
    out
}

const DIAS: [&str; 7] = [
    "domingo",
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
];
const DIAS_CURTOS: [&str; 7] = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const MESES: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];
const MESES_CURTOS: [&str; 12] = [
    "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
];

/// Troca `%A %a %B %b %h` pelos nomes em português antes do chrono (que só
/// sabe inglês). `%%` continua sendo um "%" literal.
fn nomes_em_portugues(format: &str, now: &DateTime<Local>) -> String {
    let dia = now.weekday().num_days_from_sunday() as usize;
    let mes = now.month0() as usize;
    let mut out = String::with_capacity(format.len() + 16);
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('A') => out.push_str(DIAS[dia]),
            Some('a') => out.push_str(DIAS_CURTOS[dia]),
            Some('B') => out.push_str(MESES[mes]),
            Some('b' | 'h') => out.push_str(MESES_CURTOS[mes]),
            Some(outro) => {
                out.push('%');
                out.push(outro);
            }
            None => out.push('%'),
        }
    }
    out
}

/// Desenha modelos num tamanho de quadro fixo.
pub struct Renderer {
    width: u32,
    height: u32,
    images: HashMap<PathBuf, Option<Arc<Pixmap>>>,
    layers: HashMap<u64, Arc<Pixmap>>,
    /// Vídeo das entradas para as camadas Entrada.
    feeds: Option<Arc<InputFeeds>>,
    /// Prévia do Composer: camada Entrada sem vídeo aparece como um quadro
    /// cinza com o número (no ar, fica vazia).
    placeholders: bool,
    /// Formas (arredondado, elipse) que recortam o vídeo das camadas Entrada.
    masks: HashMap<u64, Arc<Mask>>,
    /// Escala das camadas Entrada (SIMD; guarda os buffers entre quadros).
    resizer: Resizer,
    /// Quadro com a cor multiplicada pelo alfa (só entrada com key/transparência).
    premultiplied: Vec<u8>,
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
            feeds: None,
            placeholders: false,
            masks: HashMap::new(),
            resizer: Resizer::new(),
            premultiplied: Vec::new(),
        }
    }

    /// De onde as camadas Entrada tiram o vídeo.
    #[must_use]
    pub fn with_feeds(mut self, feeds: Arc<InputFeeds>) -> Self {
        self.feeds = Some(feeds);
        self
    }

    /// Camada Entrada sem vídeo vira um quadro cinza com o número (Composer).
    #[must_use]
    pub fn with_placeholders(mut self) -> Self {
        self.placeholders = true;
        self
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
        if self.masks.len() > MAX_CACHED_LAYERS {
            self.masks.clear();
        }
        for layer in model.layers.iter().filter(|l| l.visible) {
            let (anim, p) = progress(layer, phase);
            if p <= 0.0 {
                continue;
            }
            let geo = self.geometry(layer);
            let content = if layer.kind == LayerKind::Input {
                self.input_layer(layer, &geo)
            } else {
                self.layer_content(layer, values, &geo, elapsed, now)
            };
            let Some(content) = content else {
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
            LayerKind::Box | LayerKind::Image | LayerKind::Input => String::new(),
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
            LayerKind::Box => {
                let outline =
                    (layer.border > 0.0).then(|| (layer.border / 100.0 * geo.frame_h, layer.color));
                draw_shape(&mut pix, layer.shape, radius, layer.fill, outline);
            }
            LayerKind::Text | LayerKind::Clock => {
                fill_shape(&mut pix, layer.shape, radius, layer.fill);
                if let Some(font) = text_font(layer.font, &layer.font_name, layer.bold) {
                    let pad = if layer.fill.is_some() { px * 0.45 } else { 0.0 };
                    draw_text(&mut pix, &font, px, &text, layer.color, layer.align, pad);
                }
            }
            LayerKind::Image => {
                fill_shape(&mut pix, layer.shape, radius, layer.fill);
                if let Some(img) = image.as_deref().and_then(|p| self.image(p)) {
                    draw_contained(&mut pix, &img);
                }
            }
            // Desenhada em `input_layer` (sem cache).
            LayerKind::Input => {}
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
        let px = layer.font_size / 100.0 * geo.frame_h;
        let key = content_key(layer, text, None, geo, "faixa");
        let strip = match self.layers.get(&key) {
            Some(s) => Arc::clone(s),
            None => {
                let font = text_font(layer.font, &layer.font_name, layer.bold)?;
                let text_w = line_width(&font, px, text).ceil();
                let gap = layer.scroll_gap.max(0.0).round();
                let strip_w = (text_w + gap).max(1.0) as u32;
                let mut strip = Pixmap::new(strip_w, geo.h)?;
                draw_text(
                    &mut strip,
                    &font,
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

    /// Camada Entrada: o quadro atual da entrada escalado no retângulo, com a
    /// borda (cor de `fill`) e a forma (retângulo, arredondado, elipse).
    fn input_layer(&mut self, layer: &OverlayLayer, geo: &Geometry) -> Option<Arc<Pixmap>> {
        let frame = self.feeds.as_ref().and_then(|f| f.frame(layer.input));
        if frame.is_none() && !self.placeholders {
            return None;
        }
        let mut pix = Pixmap::new(geo.w, geo.h)?;
        let (bw, bh) = (geo.w as f32, geo.h as f32);
        let border = (layer.border / 100.0 * geo.frame_h)
            .round()
            .min(bw.min(bh) / 3.0)
            .max(0.0);
        let radius = layer.radius / 100.0 * geo.frame_h;
        let inner = Area {
            x: border,
            y: border,
            w: (bw - 2.0 * border).max(1.0),
            h: (bh - 2.0 * border).max(1.0),
        };
        // "Imagem inteira": o vídeo encolhe para caber e a borda acompanha.
        let video = match (&frame, layer.fit) {
            (Some(f), VideoFit::Inteira) => inner.fit(f.width() as f32 / f.height().max(1) as f32),
            _ => inner,
        }
        .snapped();
        let color = layer.fill.unwrap_or([0xFF, 0xFF, 0xFF, 0xFF]);
        if border > 0.0 {
            fill_shape_in(&mut pix, video.grow(border), layer.shape, radius, color);
        }
        let inner_radius = (radius - border).max(0.0);
        let Some(frame) = frame else {
            // Prévia do Composer: onde a entrada vai aparecer.
            fill_shape_in(
                &mut pix,
                video,
                layer.shape,
                inner_radius,
                [0x2A, 0x2D, 0x33, 0xFF],
            );
            let label = if layer.input == 0 {
                "Escolha a entrada".to_owned()
            } else {
                format!("Entrada {}", layer.input)
            };
            if let (Some(fonts), Some(mut text)) =
                (Fonts::get(), Pixmap::new(video.w as u32, video.h as u32))
            {
                // (min/max em vez de clamp: em quadro pequeno o teto fica abaixo do piso.)
                let px = (video.h * 0.12).min(geo.frame_h * 0.06).max(6.0);
                draw_text(
                    &mut text,
                    fonts.font(FontFamily::Sans, true),
                    px,
                    &label,
                    [0xC8, 0xCC, 0xD2, 0xFF],
                    TextAlign::Center,
                    px * 0.4,
                );
                pix.draw_pixmap(
                    video.x as i32,
                    video.y as i32,
                    text.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            return Some(Arc::new(pix));
        };
        let (fw, fh) = (frame.width() as f32, frame.height() as f32);
        let source = match layer.fit {
            VideoFit::Preencher => Area {
                x: 0.0,
                y: 0.0,
                w: fw,
                h: fh,
            }
            .crop_to(video.w / video.h),
            _ => Area {
                x: 0.0,
                y: 0.0,
                w: fw,
                h: fh,
            },
        };
        let scaled = self.scale_frame(&frame, source, video.w as u32, video.h as u32)?;
        let mask = if layer.shape == Shape::Rectangle {
            None
        } else {
            self.mask(geo, video, layer.shape, inner_radius)
        };
        match mask {
            Some(mask) => pix.draw_pixmap(
                video.x as i32,
                video.y as i32,
                scaled.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&mask),
            ),
            // Vídeo ocupando a camada toda (sem borda): já é o conteúdo.
            None if border == 0.0 && scaled.width() == geo.w && scaled.height() == geo.h => {
                return Some(Arc::new(scaled));
            }
            None => blit(&mut pix, &scaled, video.x as i32, video.y as i32, None, 1.0),
        }
        Some(Arc::new(pix))
    }

    /// Escala o trecho `source` do quadro para `w`×`h` num `Pixmap`
    /// (pré-multiplicado, como o `tiny-skia` quer). Convolução bilinear com
    /// SIMD: reduzindo, cada pixel junta todos os de origem que cobre (sem
    /// serrilhar). Vídeo opaco (o comum) vai direto, sem cópia.
    fn scale_frame(&mut self, frame: &VideoFrame, source: Area, w: u32, h: u32) -> Option<Pixmap> {
        let mut out = Pixmap::new(w.max(1), h.max(1))?;
        let (fw, fh) = (frame.width(), frame.height());
        let data = frame.data();
        if fw == 0 || fh == 0 || data.len() < fw as usize * fh as usize * 4 {
            return None;
        }
        let opaque = data.chunks_exact(4).fold(0xFF, |all, px| all & px[3]) == 0xFF;
        let src = if opaque {
            ImageRef::new(fw, fh, data, PixelType::U8x4).ok()?
        } else {
            // Key/transparência: cor × alfa antes de escalar (as bordas do
            // recorte não escurecem) e o resultado já sai pré-multiplicado.
            self.premultiplied.resize(data.len(), 0);
            let straight = ImageRef::new(fw, fh, data, PixelType::U8x4).ok()?;
            let mut premul =
                Image::from_slice_u8(fw, fh, &mut self.premultiplied, PixelType::U8x4).ok()?;
            MulDiv::new().multiply_alpha(&straight, &mut premul).ok()?;
            ImageRef::new(fw, fh, &self.premultiplied, PixelType::U8x4).ok()?
        };
        let (ow, oh) = (out.width(), out.height());
        let mut dst = Image::from_slice_u8(ow, oh, out.data_mut(), PixelType::U8x4).ok()?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
            .crop(
                f64::from(source.x),
                f64::from(source.y),
                f64::from(source.w),
                f64::from(source.h),
            )
            .use_alpha(false);
        self.resizer.resize(&src, &mut dst, &options).ok()?;
        Some(out)
    }

    /// Máscara (do tamanho da camada) com a forma no retângulo do vídeo.
    fn mask(&mut self, geo: &Geometry, area: Area, shape: Shape, radius: f32) -> Option<Arc<Mask>> {
        let mut h = DefaultHasher::new();
        (geo.w, geo.h, shape).hash(&mut h);
        for v in [area.x, area.y, area.w, area.h, radius] {
            v.to_bits().hash(&mut h);
        }
        let key = h.finish();
        if let Some(hit) = self.masks.get(&key) {
            return Some(Arc::clone(hit));
        }
        let mut mask = Mask::new(geo.w, geo.h)?;
        let path = shape_path(shape, radius, area.w, area.h)?;
        mask.fill_path(
            &path,
            FillRule::Winding,
            true,
            Transform::from_translate(area.x, area.y),
        );
        let mask = Arc::new(mask);
        self.masks.insert(key, Arc::clone(&mask));
        Some(mask)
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

/// Retângulo em pixels dentro de uma camada (ou de um quadro de vídeo).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    /// O maior retângulo com a proporção `aspect` que cabe aqui, centrado.
    fn fit(self, aspect: f32) -> Self {
        let aspect = aspect.max(0.01);
        let (w, h) = if self.w / self.h > aspect {
            (self.h * aspect, self.h)
        } else {
            (self.w, self.w / aspect)
        };
        Self {
            x: self.x + (self.w - w) / 2.0,
            y: self.y + (self.h - h) / 2.0,
            w,
            h,
        }
    }

    /// Corta o centro na proporção `aspect` (o que "Preencher" mostra).
    fn crop_to(self, aspect: f32) -> Self {
        self.fit(aspect)
    }

    /// Cresce `by` pixels para cada lado (a borda).
    fn grow(self, by: f32) -> Self {
        Self {
            x: self.x - by,
            y: self.y - by,
            w: self.w + 2.0 * by,
            h: self.h + 2.0 * by,
        }
    }

    /// Em pixels inteiros (vídeo nítido, sem meia linha borrada).
    fn snapped(self) -> Self {
        let (x0, y0) = (self.x.round(), self.y.round());
        let (x1, y1) = ((self.x + self.w).round(), (self.y + self.h).round());
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(1.0),
            h: (y1 - y0).max(1.0),
        }
    }
}

/// Pinta a forma em `area` (borda, fundo da prévia).
fn fill_shape_in(pix: &mut Pixmap, area: Area, shape: Shape, radius: f32, [r, g, b, a]: Rgba) {
    if a == 0 {
        return;
    }
    let Some(path) = shape_path(shape, radius, area.w, area.h) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    paint.anti_alias = true;
    pix.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::from_translate(area.x, area.y),
        None,
    );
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
    layer.font_name.hash(&mut h);
    layer.font_size.to_bits().hash(&mut h);
    layer.bold.hash(&mut h);
    layer.color.hash(&mut h);
    layer.align.hash(&mut h);
    layer.fill.hash(&mut h);
    layer.shape.hash(&mut h);
    layer.radius.to_bits().hash(&mut h);
    layer.border.to_bits().hash(&mut h);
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
    let (tx, ty) = (
        geo.x + dx + bw * (1.0 - scale) / 2.0,
        geo.y + dy + bh * (1.0 - scale) / 2.0,
    );
    if scale == 1.0 && tx.fract() == 0.0 && ty.fract() == 0.0 {
        // O caso comum (parada no lugar, deslizando, wipe, fade): sem escala.
        blit(frame, content, tx as i32, ty as i32, crop, opacity);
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
    let paint = PixmapPaint {
        opacity,
        blend_mode: BlendMode::SourceOver,
        quality: FilterQuality::Bilinear,
    };
    let transform = Transform::from_row(scale, 0.0, 0.0, scale, tx, ty);
    frame.draw_pixmap(0, 0, src.as_ref(), &paint, transform, None);
}

/// Põe `src` sobre `dst` com o canto em (`x`, `y`), sem escala ("source over",
/// pré-multiplicado), só as `width` primeiras colunas (wipe) e com `opacity`.
/// Bem mais leve que o `draw_pixmap` do tiny-skia, que passa cada pixel pelo
/// pipeline inteiro: transparente pula, opaco copia, o resto mistura.
fn blit(dst: &mut Pixmap, src: &Pixmap, x: i32, y: i32, width: Option<u32>, opacity: f32) {
    let op = (opacity.clamp(0.0, 1.0) * 255.0).round() as u32;
    let sw = src.width().min(width.unwrap_or(u32::MAX)) as i32;
    let (dw, dh) = (dst.width() as i32, dst.height() as i32);
    let (x0, y0) = (x.max(0), y.max(0));
    let (x1, y1) = ((x + sw).min(dw), (y + src.height() as i32).min(dh));
    if op == 0 || x0 >= x1 || y0 >= y1 {
        return;
    }
    let n = (x1 - x0) as usize * 4;
    let stride = src.width() as usize * 4;
    let (from, to) = (src.data(), dst.data_mut());
    for row in y0..y1 {
        let s = ((row - y) as usize) * stride + (x0 - x) as usize * 4;
        let d = (row as usize * dw as usize + x0 as usize) * 4;
        let (Some(s), Some(d)) = (from.get(s..s + n), to.get_mut(d..d + n)) else {
            return;
        };
        for (dp, sp) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
            let sa = u32::from(sp[3]);
            if sa == 0 {
                continue;
            }
            if op == 255 {
                if sa == 255 {
                    dp.copy_from_slice(sp);
                    continue;
                }
                let keep = 255 - sa;
                for (dc, &sc) in dp.iter_mut().zip(sp) {
                    *dc = (u32::from(sc) + div255(u32::from(*dc) * keep)).min(255) as u8;
                }
            } else {
                let keep = 255 - div255(sa * op);
                for (dc, &sc) in dp.iter_mut().zip(sp) {
                    *dc =
                        (div255(u32::from(sc) * op) + div255(u32::from(*dc) * keep)).min(255) as u8;
                }
            }
        }
    }
}

/// `v / 255` arredondado (v até 255·255).
fn div255(v: u32) -> u32 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// Preenche o retângulo todo com a forma.
fn fill_shape(pix: &mut Pixmap, shape: Shape, radius: f32, fill: Option<Rgba>) {
    draw_shape(pix, shape, radius, fill, None);
}

/// A forma ocupando o retângulo todo: preenchida (`fill`) e/ou com contorno
/// (espessura em pixels, cor). O contorno fica inteiro por dentro do retângulo.
fn draw_shape(
    pix: &mut Pixmap,
    shape: Shape,
    radius: f32,
    fill: Option<Rgba>,
    outline: Option<(f32, Rgba)>,
) {
    let (w, h) = (pix.width() as f32, pix.height() as f32);
    let outline = outline
        .map(|(width, color)| (width.min(w.min(h) / 2.0), color))
        .filter(|&(width, [.., a])| width > 0.0 && a > 0);
    // Com contorno, o caminho anda meia espessura para dentro.
    let inset = outline.map_or(0.0, |(width, _)| width / 2.0);
    let Some(path) = shape_path(
        shape,
        (radius - inset).max(0.0),
        (w - 2.0 * inset).max(1.0),
        (h - 2.0 * inset).max(1.0),
    ) else {
        return;
    };
    let at = Transform::from_translate(inset, inset);
    if let Some([r, g, b, a]) = fill.filter(|c| c[3] > 0) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        paint.anti_alias = true;
        pix.fill_path(&path, &paint, FillRule::Winding, at, None);
    }
    if let Some((width, [r, g, b, a])) = outline {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            // Pontas finas (estrela, triângulo) em quina viva passariam do retângulo.
            line_join: if shape.has_corner_radius() {
                LineJoin::Miter
            } else {
                LineJoin::Round
            },
            ..Stroke::default()
        };
        pix.stroke_path(&path, &paint, &stroke, at, None);
    }
}

/// Polígono com pontos em frações do retângulo (0–1), esticado para `w`×`h`.
fn polygon(points: &[(f32, f32)], w: f32, h: f32) -> Option<SkPath> {
    let (first, rest) = points.split_first()?;
    let mut pb = PathBuilder::new();
    pb.move_to(first.0 * w, first.1 * h);
    for (x, y) in rest {
        pb.line_to(x * w, y * h);
    }
    pb.close();
    pb.finish()
}

/// Polígono regular (ou estrela, com `inner` > 0) começando no ângulo `start`
/// (graus; −90 = ponta para cima), esticado para encher o retângulo.
fn regular(sides: usize, start: f32, inner: f32, w: f32, h: f32) -> Option<SkPath> {
    let count = if inner > 0.0 { sides * 2 } else { sides };
    let step = std::f32::consts::TAU / count as f32;
    let raw: Vec<(f32, f32)> = (0..count)
        .map(|i| {
            let r = if inner > 0.0 && i % 2 == 1 {
                inner
            } else {
                1.0
            };
            let a = start.to_radians() + step * i as f32;
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let (min_x, max_x) = raw.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p.0), hi.max(p.0))
    });
    let (min_y, max_y) = raw.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p.1), hi.max(p.1))
    });
    let (sx, sy) = ((max_x - min_x).max(1e-6), (max_y - min_y).max(1e-6));
    let points: Vec<(f32, f32)> = raw
        .iter()
        .map(|(x, y)| ((x - min_x) / sx, (y - min_y) / sy))
        .collect();
    polygon(&points, w, h)
}

fn shape_path(shape: Shape, radius: f32, w: f32, h: f32) -> Option<SkPath> {
    let rect = Rect::from_xywh(0.0, 0.0, w, h)?;
    let r = match shape {
        Shape::Ellipse => return PathBuilder::from_oval(rect),
        Shape::Triangle => return polygon(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)], w, h),
        Shape::Diamond => {
            return polygon(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)], w, h);
        }
        Shape::Parallelogram => {
            // Inclinação de ~27° (meia altura), sem passar de 30% da largura.
            let slant = (h * 0.5).min(w * 0.3) / w;
            return polygon(
                &[(slant, 0.0), (1.0, 0.0), (1.0 - slant, 1.0), (0.0, 1.0)],
                w,
                h,
            );
        }
        Shape::Pentagon => return regular(5, -90.0, 0.0, w, h),
        Shape::Hexagon => return regular(6, 0.0, 0.0, w, h),
        // Raio interno da estrela regular de 5 pontas: 0,382 do externo.
        Shape::Star => return regular(5, -90.0, 0.381_966, w, h),
        Shape::Arrow => {
            // Ponta com até metade do comprimento; haste com 40% da altura.
            let head = ((h * 0.6).min(w * 0.5) / w).min(1.0);
            let neck = 1.0 - head;
            return polygon(
                &[
                    (0.0, 0.3),
                    (neck, 0.3),
                    (neck, 0.0),
                    (1.0, 0.5),
                    (neck, 1.0),
                    (neck, 0.7),
                    (0.0, 0.7),
                ],
                w,
                h,
            );
        }
        Shape::Rounded if radius <= 0.0 => w.min(h) * 0.2,
        Shape::Rectangle | Shape::Rounded => radius,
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
    use chrono::TimeZone as _;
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
        // Nomes em português; "%%" continua literal.
        let dia = Local
            .with_ymd_and_hms(2026, 12, 16, 14, 5, 0)
            .single()
            .expect("data válida");
        assert_eq!(
            clock_text("%A, %d de %B de %Y", &dia),
            "quarta-feira, 16 de dezembro de 2026"
        );
        assert_eq!(clock_text("%a %d %b", &dia), "qua 16 dez");
        let primeiro = Local
            .with_ymd_and_hms(2026, 3, 1, 9, 0, 0)
            .single()
            .expect("data válida");
        assert_eq!(clock_text("%-d de %B", &primeiro), "1 de março");
        assert_eq!(clock_text("100%% %H:%M", &dia), "100% 14:05");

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

    /// Camada Entrada na metade esquerda (borda branca) e outra na direita.
    fn side_by_side() -> OverlayModel {
        let left = OverlayLayer {
            x: 0.0,
            y: 0.0,
            width: 50.0,
            height: 100.0,
            border: 5.0,
            anim_in: Animation::None,
            ..OverlayLayer::new(1, LayerKind::Input)
        };
        let right = OverlayLayer {
            x: 50.0,
            input: 2,
            border: 0.0,
            shape: Shape::Ellipse,
            ..left.clone()
        };
        OverlayModel {
            layers: vec![left, right],
            ..OverlayModel::default()
        }
    }

    fn feeds(colors: &[[u8; 4]]) -> Arc<InputFeeds> {
        let feeds = InputFeeds::new();
        feeds.set(
            colors
                .iter()
                .map(|c| {
                    let slot = Arc::new(sintonia_core::FrameSlot::new());
                    slot.publish(Arc::new(VideoFrame::solid(64, 36, *c)));
                    Some(slot)
                })
                .collect(),
        );
        feeds
    }

    #[test]
    fn input_layers_show_live_video_with_border_and_shape() {
        const RED: [u8; 4] = [200, 20, 20, 255];
        const BLUE: [u8; 4] = [20, 20, 200, 255];
        let model = side_by_side();
        let mut r = Renderer::new(200, 100).with_feeds(feeds(&[RED, BLUE]));
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(f.pixel(50, 50), Some(RED), "câmera 1 na metade esquerda");
        assert_eq!(f.pixel(1, 50), Some([255, 255, 255, 255]), "borda branca");
        assert_eq!(f.pixel(150, 50), Some(BLUE), "câmera 2 na direita");
        assert_eq!(f.pixel(101, 2).map(|p| p[3]), Some(0), "fora da elipse");
        // O vídeo mudou: o próximo desenho já mostra (sem cache).
        r.feeds = Some(feeds(&[BLUE, RED]));
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(f.pixel(50, 50), Some(BLUE));
        assert!(has_motion(&model));
    }

    /// Entrada com key (transparente) e meio transparente: o recorte continua
    /// transparente e a cor não escurece (pré-multiplica antes de escalar).
    #[test]
    fn keyed_input_keeps_its_transparency() {
        let model = OverlayModel {
            layers: vec![OverlayLayer {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
                anim_in: Animation::None,
                ..OverlayLayer::new(1, LayerKind::Input)
            }],
            ..OverlayModel::default()
        };
        let mut r = Renderer::new(32, 18).with_feeds(feeds(&[[200, 40, 10, 0]]));
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(f.pixel(16, 9).map(|p| p[3]), Some(0), "key: transparente");
        let mut r = Renderer::new(32, 18).with_feeds(feeds(&[[200, 40, 10, 128]]));
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        let px = f.pixel(16, 9).expect("pixel");
        assert_eq!(px[3], 128);
        for (got, want) in px.iter().zip([200u8, 40, 10]) {
            assert!(got.abs_diff(want) <= 2, "cor {px:?} (esperado ≈ {want})");
        }
    }

    /// A mistura rápida (camada parada no lugar) dá o mesmo que o tiny-skia.
    #[test]
    fn fast_blend_matches_tiny_skia() {
        let mut base = Pixmap::new(40, 20).expect("base");
        base.fill(tiny_skia::Color::from_rgba8(10, 120, 200, 255));
        let mut layer = Pixmap::new(24, 12).expect("camada");
        for (i, px) in layer.data_mut().chunks_exact_mut(4).enumerate() {
            let a = (i * 37 % 256) as u8;
            // Pré-multiplicado: cor ≤ alfa.
            px.copy_from_slice(&[a / 2, a, a / 3, a]);
        }
        for opacity in [1.0, 0.6] {
            let mut fast = base.clone();
            blit(&mut fast, &layer, 7, 5, None, opacity);
            let mut reference = base.clone();
            reference.draw_pixmap(
                7,
                5,
                layer.as_ref(),
                &PixmapPaint {
                    opacity,
                    blend_mode: BlendMode::SourceOver,
                    quality: FilterQuality::Nearest,
                },
                Transform::identity(),
                None,
            );
            for (a, b) in fast.data().iter().zip(reference.data()) {
                assert!(a.abs_diff(*b) <= 1, "opacidade {opacity}: {a} × {b}");
            }
        }
        // Wipe: só as primeiras colunas; fora do quadro não estoura.
        let mut cut = base.clone();
        blit(&mut cut, &layer, 30, 15, Some(4), 1.0);
        assert_eq!(cut.pixel(35, 16), base.pixel(35, 16), "além das 4 colunas");
    }

    #[test]
    fn input_layer_without_video_is_empty_on_air_and_grey_in_composer() {
        let model = side_by_side();
        let mut air = Renderer::new(200, 100).with_feeds(InputFeeds::new());
        let f = air.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert!(f.data().chunks_exact(4).all(|p| p[3] == 0), "no ar: nada");
        let mut composer = Renderer::new(200, 100).with_placeholders();
        let f = composer.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(
            f.pixel(10, 20).map(|p| p[3]),
            Some(255),
            "Composer: onde fica"
        );
    }

    #[test]
    fn whole_image_fits_inside_and_border_follows() {
        // Quadro 4:3 numa camada larga: "Imagem inteira" deixa os lados vazios.
        let feeds = InputFeeds::new();
        let slot = Arc::new(sintonia_core::FrameSlot::new());
        slot.publish(Arc::new(VideoFrame::solid(40, 30, [10, 200, 10, 255])));
        feeds.set(vec![Some(slot)]);
        let layer = OverlayLayer {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
            fit: VideoFit::Inteira,
            border: 0.0,
            anim_in: Animation::None,
            ..OverlayLayer::new(1, LayerKind::Input)
        };
        let model = OverlayModel {
            layers: vec![layer],
            ..OverlayModel::default()
        };
        let mut r = Renderer::new(200, 100).with_feeds(feeds);
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        assert_eq!(f.pixel(100, 50), Some([10, 200, 10, 255]));
        assert_eq!(f.pixel(5, 50).map(|p| p[3]), Some(0), "faixa vazia ao lado");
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
    fn every_shape_fills_its_center_and_stays_inside() {
        for shape in Shape::ALL {
            assert!(shape_path(shape, 4.0, 40.0, 20.0).is_some(), "{shape:?}");
            let Some(mut pix) = Pixmap::new(60, 40) else {
                panic!("pixmap");
            };
            draw_shape(&mut pix, shape, 4.0, Some([200, 20, 20, 255]), None);
            let alpha = |x: u32, y: u32| pix.pixel(x, y).map_or(0, |p| p.alpha());
            assert_eq!(alpha(30, 22), 255, "{shape:?}: o centro deve ser pintado");
            let painted = pix.pixels().iter().filter(|p| p.alpha() > 0).count();
            // Nenhuma enche o retângulo todo, menos o retângulo.
            if shape != Shape::Rectangle {
                assert!(painted < 60 * 40, "{shape:?}");
            }
            assert!(
                painted > 60 * 40 / 4,
                "{shape:?}: só {painted} pixels pintados"
            );
        }
    }

    /// Forma vazada: só o contorno (na cor do texto), inteiro dentro da camada.
    #[test]
    fn shape_outline_without_fill() {
        let mut model = OverlayModel::default();
        model.layers.push(OverlayLayer {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 50.0,
            shape: Shape::Ellipse,
            fill: None,
            border: 5.0,
            color: [0x00, 0x00, 0xFF, 0xFF],
            anim_in: Animation::None,
            ..OverlayLayer::new(1, LayerKind::Box)
        });
        let mut r = Renderer::new(200, 100);
        let f = r.render_frame(&model, &values(), Phase::Hold, Duration::ZERO, &now());
        // Camada: x 20–120, y 10–60. Centro vazio; borda de cima azul.
        assert_eq!(f.pixel(70, 35).map(|p| p[3]), Some(0), "centro vazado");
        let [rr, g, b, a] = f.pixel(70, 12).expect("pixel");
        assert!(b > 200 && rr < 60 && g < 60 && a > 200, "{rr} {g} {b} {a}");
        // Nada fora da camada.
        assert_eq!(f.pixel(70, 8).map(|p| p[3]), Some(0));
    }
}
