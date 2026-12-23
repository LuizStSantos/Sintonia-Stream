//! Utilitários GStreamer internos.

use gst::prelude::*;
use gst_video::prelude::*;
use std::sync::Arc;
use std::time::Duration;

use sintonia_core::frame::SharedBytes;
use sintonia_core::source_yuv::{Field, Fit, SourceLayout, SourcePlane, SourceYuv, YuvRange};
use sintonia_core::{VideoFrame, YuvMatrix};

use crate::error::{MediaError, MediaResult};

/// Cria um elemento, traduzindo a falha para um erro amigável.
pub(crate) fn make(factory: &str) -> MediaResult<gst::Element> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| MediaError::MissingElement(factory.to_owned()))
}

/// Threads de um decodificador de software até 1080p (acima disso, o dobro).
const DECODER_THREADS: i32 = 2;
/// Pixels de 1920×1088: acima disso (2K, 4K) o decodificador ganha mais threads.
const FULL_HD_PIXELS: i64 = 1920 * 1088;

/// Decodificadores de software (libav: H.264, H.265, ProRes…) abrem, no
/// automático, uma thread por núcleo — e cada thread guarda quadros próprios:
/// num PC de 16 núcleos são centenas de MB por VT (e mais atraso). Duas
/// threads decodificam 1080p com folga; acima disso, quatro. Vale para tudo
/// o que o `decodebin`/`uridecodebin` montar dentro de `bin`.
pub(crate) fn limit_decoder_threads(bin: &gst::Element) {
    let Some(bin) = bin.downcast_ref::<gst::Bin>() else {
        return;
    };
    bin.connect_deep_element_added(|_, _, element| {
        let libav = element
            .factory()
            .is_some_and(|f| f.name().starts_with("avdec_"))
            && element.find_property("max-threads").is_some();
        if !libav {
            return;
        }
        element.set_property("max-threads", DECODER_THREADS);
        // O tamanho só chega nas caps, antes de o decodificador abrir.
        let Some(pad) = element.static_pad("sink") else {
            return;
        };
        let weak = element.downgrade();
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(event)) = &info.data
                && let gst::EventView::Caps(caps) = event.view()
                && let Some(s) = caps.caps().structure(0)
                && let (Ok(w), Ok(h)) = (s.get::<i32>("width"), s.get::<i32>("height"))
                && let Some(decoder) = weak.upgrade()
            {
                let big = i64::from(w) * i64::from(h) > FULL_HD_PIXELS;
                decoder.set_property(
                    "max-threads",
                    if big {
                        DECODER_THREADS * 2
                    } else {
                        DECODER_THREADS
                    },
                );
            }
            gst::PadProbeReturn::Ok
        });
    });
}

/// Caps RGBA na resolução pedida (pixels quadrados).
pub(crate) fn rgba_caps(width: u32, height: u32) -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .field("width", i32::try_from(width).unwrap_or(i32::MAX))
        .field("height", i32::try_from(height).unwrap_or(i32::MAX))
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build()
}

/// Caps de áudio interno: F32LE 48 kHz estéreo intercalado.
pub(crate) fn audio_caps() -> gst::Caps {
    let fmt = sintonia_core::AUDIO_FORMAT;
    gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field("rate", i32::try_from(fmt.sample_rate).unwrap_or(48_000))
        .field("channels", i32::try_from(fmt.channels).unwrap_or(2))
        .field("layout", "interleaved")
        .build()
}

/// Bytes RGBA de um buffer do GStreamer, sem cópia: o buffer fica vivo (e
/// mapeado) enquanto o quadro existir e volta ao pool quando ele some.
struct GstBytes {
    map: gst::MappedBuffer<gst::buffer::Readable>,
    start: usize,
    len: usize,
}

impl AsRef<[u8]> for GstBytes {
    fn as_ref(&self) -> &[u8] {
        self.map
            .as_slice()
            .get(self.start..self.start + self.len)
            .unwrap_or_default()
    }
}

/// Memória comum (RAM) num pedaço só: pode ficar presa ao quadro sem travar
/// ninguém. Memória de câmera ou placa (mmap, DMA, D3D11) é copiada, porque a
/// origem tem poucos buffers e para se o mixer segurar algum.
fn can_borrow(buffer: &gst::BufferRef) -> bool {
    buffer.n_memory() == 1 && buffer.peek_memory(0).is_type("SystemMemory")
}

/// `gst::Sample` RGBA → [`VideoFrame`]. Sem cópia quando dá (RAM comum, sem
/// sobra no fim das linhas); senão copia respeitando o stride.
pub(crate) fn sample_to_frame(sample: &gst::Sample) -> Option<VideoFrame> {
    let buffer = sample.buffer()?;
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).ok()?;
    let (w, h) = (info.width() as usize, info.height() as usize);
    let stride = usize::try_from(*frame.info().stride().first()?).ok()?;
    let src = frame.plane_data(0).ok()?;
    let row = w * 4;
    if stride == row
        && can_borrow(buffer)
        && let Some(owned) = sample.buffer_owned()
        && let Ok(map) = owned.into_mapped_buffer_readable()
    {
        // Mesma memória mapeada duas vezes: o plano começa neste deslocamento.
        let start = (src.as_ptr() as usize).checked_sub(map.as_slice().as_ptr() as usize);
        if let Some(start) = start
            && start + row * h <= map.size()
        {
            let bytes: SharedBytes = Arc::new(GstBytes {
                map,
                start,
                len: row * h,
            });
            return VideoFrame::from_shared(info.width(), info.height(), bytes).ok();
        }
    }
    let data = if stride == row {
        src.get(..row * h)?.to_vec()
    } else {
        let mut out = Vec::with_capacity(row * h);
        for y in 0..h {
            out.extend_from_slice(src.get(y * stride..y * stride + row)?);
        }
        out
    };
    VideoFrame::new(info.width(), info.height(), data).ok()
}

/// Caps dos YUV que a placa converte sozinha (o que decodificadores, câmeras
/// e placas de captura costumam entregar).
pub(crate) fn source_yuv_caps() -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field(
            "format",
            gst::List::new(
                [
                    SourceLayout::Nv12,
                    SourceLayout::I420,
                    SourceLayout::Uyvy,
                    SourceLayout::Yuy2,
                ]
                .map(SourceLayout::gst_format),
            ),
        )
        .build()
}

/// Matriz e faixa de cor das caps; sem elas, o padrão do GStreamer pela
/// altura (o mesmo que o `videoconvert` usaria).
fn source_colour(info: &gst_video::VideoInfo) -> (YuvMatrix, YuvRange) {
    let c = info.colorimetry();
    let matrix = match c.matrix() {
        gst_video::VideoColorMatrix::Bt709 => YuvMatrix::Bt709,
        gst_video::VideoColorMatrix::Bt601 | gst_video::VideoColorMatrix::Fcc => YuvMatrix::Bt601,
        gst_video::VideoColorMatrix::Bt2020 => YuvMatrix::Bt2020,
        _ => YuvMatrix::gstreamer_default(info.height()),
    };
    let range = match c.range() {
        gst_video::VideoColorRange::Range0_255 => YuvRange::Full,
        _ => YuvRange::Limited,
    };
    (matrix, range)
}

/// `gst::Sample` YUV de origem → quadro do tamanho `canvas` que guarda os
/// planos como chegaram (a placa converte, encaixa e desentrelaça; o RGBA, se
/// alguém pedir, sai da mesma conta no processador). Sem cópia quando dá.
/// Entrelaçado: o quadro mostra o primeiro campo, e [`YuvSample::second`] diz
/// qual vem depois e quando.
pub(crate) fn sample_to_yuv(sample: &gst::Sample, canvas: (u32, u32)) -> Option<YuvSample> {
    let buffer = sample.buffer()?;
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let layout = SourceLayout::from_gst(info.format().to_str())?;
    let first = first_field(&info, buffer)?;
    // O segundo campo meio quadro depois (a duração do quadro, ou o fps).
    let frame_time = buffer.duration().map(Duration::from).or_else(|| {
        let fps = info.fps();
        let (n, d) = (
            u64::try_from(fps.numer()).ok()?,
            u64::try_from(fps.denom()).ok()?,
        );
        (n > 0).then(|| Duration::from_nanos(d.saturating_mul(1_000_000_000) / n))
    });
    let second = first.and_then(|f| Some((f.other(), frame_time? / 2)));
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).ok()?;
    let (w, h) = (info.width(), info.height());
    let (matrix, range) = source_colour(&info);
    let par = info.par();
    let par = (
        u32::try_from(par.numer()).ok()?.max(1),
        u32::try_from(par.denom()).ok()?.max(1),
    );
    let fit = Fit::inside(w, h, par, canvas);
    let strides = frame.info().stride();
    let make = |planes, data| {
        SourceYuv::new(layout, (w, h), matrix, range, planes, data, canvas, fit)
            .ok()
            .map(|source| YuvSample {
                source: source.with_field(first),
                second,
            })
    };
    if can_borrow(buffer)
        && let Some(owned) = sample.buffer_owned()
        && let Ok(map) = owned.into_mapped_buffer_readable()
    {
        // Mesma memória mapeada duas vezes: cada plano começa num deslocamento.
        let base = map.as_slice().as_ptr() as usize;
        let planes: Option<Vec<SourcePlane>> = (0..layout.planes())
            .map(|i| {
                let ptr = frame.plane_data(u32::try_from(i).ok()?).ok()?.as_ptr() as usize;
                Some(SourcePlane {
                    offset: ptr.checked_sub(base)?,
                    stride: usize::try_from(*strides.get(i)?).ok()?,
                })
            })
            .collect();
        if let Some(planes) = planes {
            let len = map.size();
            let bytes: SharedBytes = Arc::new(GstBytes { map, start: 0, len });
            if let Some(f) = make(planes, bytes) {
                return Some(f);
            }
        }
    }
    // Memória de câmera/placa (ou em pedaços): copia só as linhas úteis.
    let mut data = Vec::new();
    let mut planes = Vec::with_capacity(layout.planes());
    for i in 0..layout.planes() {
        let (row, rows) = layout.plane_size(i, w, h)?;
        let stride = usize::try_from(*strides.get(i)?).ok()?;
        let src = frame.plane_data(u32::try_from(i).ok()?).ok()?;
        planes.push(SourcePlane {
            offset: data.len(),
            stride: row,
        });
        for y in 0..rows {
            data.extend_from_slice(src.get(y * stride..y * stride + row)?);
        }
    }
    make(planes, Arc::new(data))
}

/// Quadro no YUV de origem e, se é entrelaçado, o campo que aparece depois e
/// quanto depois (o primeiro já está em `source`).
pub(crate) struct YuvSample {
    pub(crate) source: SourceYuv,
    pub(crate) second: Option<(Field, Duration)>,
}

/// O campo que aparece primeiro, se o quadro é entrelaçado (`None` dentro:
/// progressivo). `None` fora: um arranjo que a placa não desentrelaça (um
/// campo por buffer).
fn first_field(info: &gst_video::VideoInfo, buffer: &gst::BufferRef) -> Option<Option<Field>> {
    use gst_video::{VideoBufferFlags, VideoFieldOrder, VideoInterlaceMode as Mode};
    let flags = VideoBufferFlags::from_bits_truncate(buffer.flags().bits());
    let interlaced = match info.interlace_mode() {
        Mode::Progressive => false,
        Mode::Interleaved => true,
        Mode::Mixed => flags.contains(VideoBufferFlags::INTERLACED),
        _ => return None,
    };
    if !interlaced {
        return Some(None);
    }
    let top_first = match info.field_order() {
        VideoFieldOrder::TopFieldFirst => true,
        VideoFieldOrder::BottomFieldFirst => false,
        _ => flags.contains(VideoBufferFlags::TFF),
    };
    Some(Some(if top_first { Field::Top } else { Field::Bottom }))
}

/// Caps que a placa desentrelaça (ou progressivas): não um campo por buffer.
pub(crate) fn interlace_supported(caps: &gst::CapsRef) -> bool {
    caps.structure(0)
        .and_then(|s| s.get::<&str>("interlace-mode").ok())
        .is_none_or(|mode| matches!(mode, "progressive" | "interleaved" | "mixed"))
        && caps
            .features(0)
            .is_none_or(|f| !f.contains("format:Interlaced"))
}

/// Lê amostras F32LE intercaladas de um `gst::Sample`.
pub(crate) fn sample_to_f32(sample: &gst::Sample, out: &mut Vec<f32>) -> bool {
    let Some(buffer) = sample.buffer() else {
        return false;
    };
    let Ok(map) = buffer.map_readable() else {
        return false;
    };
    out.clear();
    out.extend(
        map.as_slice()
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
    );
    true
}

/// Nome da estrutura das caps de um pad (`video/x-raw`, `audio/x-raw`...).
pub(crate) fn pad_media_type(pad: &gst::Pad) -> Option<String> {
    let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
    caps.structure(0).map(|s| s.name().to_string())
}
