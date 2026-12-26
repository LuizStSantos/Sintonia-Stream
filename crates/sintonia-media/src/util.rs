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

/// Foto decodifica no processador, nunca num decodificador de hardware. No
/// Mac o `uridecodebin` escolhe o `vtdec_hw` (VideoToolbox, rank acima do
/// `jpegdec`) para todo JPEG: ele decodifica em outra thread, com fila
/// própria, e na máquina virtual do macOS do CI às vezes não soltava o único
/// quadro da foto — a entrada nunca abria. Para um quadro só, o de software é
/// instantâneo e aceita JPEG de qualquer tipo. Só pula o de hardware quando há
/// um de software para as mesmas caps.
pub(crate) fn photo_uses_software_decoder(decoder: &gst::Element) {
    let Some(results) = gst::glib::Type::from_name("GstAutoplugSelectResult")
        .and_then(gst::glib::EnumClass::with_type)
    else {
        tracing::warn!("autoplug-select indisponível: a foto usa o decodificador padrão");
        return;
    };
    // GST_AUTOPLUG_SELECT_TRY = 0 e GST_AUTOPLUG_SELECT_SKIP = 2: o handler
    // sempre devolve um valor (o GLib não aceita "nenhum" neste sinal).
    const TRY: i32 = 0;
    const SKIP: i32 = 2;
    if results.to_value(TRY).is_none() || results.to_value(SKIP).is_none() {
        return;
    }
    decoder.connect("autoplug-select", false, move |args| {
        let caps = args.get(2).and_then(|v| v.get::<gst::Caps>().ok());
        let factory = args
            .get(3)
            .and_then(|v| v.get::<gst::ElementFactory>().ok());
        let skip = caps.zip(factory).is_some_and(|(caps, factory)| {
            let skip = is_hardware_decoder(&factory) && has_software_decoder(&caps);
            if skip {
                tracing::debug!(decodificador = %factory.name(), "foto: pulando o de hardware");
            }
            skip
        });
        results.to_value(if skip { SKIP } else { TRY })
    });
}

/// Decodificador de hardware (classe "Codec/Decoder/…/Hardware").
pub(crate) fn is_hardware_decoder(factory: &gst::ElementFactory) -> bool {
    factory.has_type(gst::ElementFactoryType::DECODER)
        && factory.has_type(gst::ElementFactoryType::HARDWARE)
}

/// Existe um decodificador de software que aceita `caps`.
fn has_software_decoder(caps: &gst::Caps) -> bool {
    gst::ElementFactory::factories_with_type(gst::ElementFactoryType::DECODER, gst::Rank::MARGINAL)
        .iter()
        .any(|f| !f.has_type(gst::ElementFactoryType::HARDWARE) && f.can_sink_any_caps(caps))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Resposta do `autoplug-select` (0 = tentar, 2 = pular) para `factory`.
    fn select(decoder: &gst::Element, caps: &gst::Caps, factory: &gst::ElementFactory) -> i32 {
        let pad = gst::Pad::builder(gst::PadDirection::Src).build();
        let value = decoder
            .emit_by_name_with_values(
                "autoplug-select",
                &[pad.to_value(), caps.to_value(), factory.to_value()],
            )
            .expect("autoplug-select devolve um valor");
        gst::glib::EnumValue::from_value(&value)
            .map(|(_, v)| v.value())
            .expect("valor do GstAutoplugSelectResult")
    }

    /// Cada decodificador de hardware da máquina (VideoToolbox no Mac, Vulkan,
    /// VA, D3D…) é pulado quando há um de software para o mesmo formato; o de
    /// software (jpegdec) sempre é tentado.
    #[test]
    fn photo_skips_hardware_decoders_when_software_exists() {
        crate::init().expect("GStreamer");
        let decoder = make("uridecodebin").expect("uridecodebin");
        photo_uses_software_decoder(&decoder);

        let jpeg = gst::Caps::new_empty_simple("image/jpeg");
        let jpegdec = gst::ElementFactory::find("jpegdec").expect("jpegdec");
        assert!(!is_hardware_decoder(&jpegdec));
        assert_eq!(
            select(&decoder, &jpeg, &jpegdec),
            0,
            "jpegdec deve ser tentado"
        );

        let hardware: Vec<gst::ElementFactory> = gst::ElementFactory::factories_with_type(
            gst::ElementFactoryType::DECODER,
            gst::Rank::NONE,
        )
        .into_iter()
        .filter(is_hardware_decoder)
        .collect();
        for factory in &hardware {
            let Some(name) = factory
                .static_pad_templates()
                .iter()
                .find(|t| t.direction() == gst::PadDirection::Sink)
                .and_then(|t| t.caps().structure(0).map(|s| s.name().to_string()))
            else {
                continue;
            };
            let caps = gst::Caps::new_empty_simple(name.as_str());
            let expected = if has_software_decoder(&caps) { 2 } else { 0 };
            eprintln!("{} ({name}): {expected}", factory.name());
            assert_eq!(
                select(&decoder, &caps, factory),
                expected,
                "{}",
                factory.name()
            );
        }
    }
}
