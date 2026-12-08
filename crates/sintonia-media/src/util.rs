//! Utilitários GStreamer internos.

use gst::prelude::*;
use gst_video::prelude::*;
use std::sync::Arc;

use sintonia_core::VideoFrame;
use sintonia_core::frame::SharedBytes;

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
