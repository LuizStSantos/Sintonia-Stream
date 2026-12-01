//! Utilitários GStreamer internos.

use gst::prelude::*;
use gst_video::prelude::*;
use sintonia_core::VideoFrame;

use crate::error::{MediaError, MediaResult};

/// Cria um elemento, traduzindo a falha para um erro amigável.
pub(crate) fn make(factory: &str) -> MediaResult<gst::Element> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| MediaError::MissingElement(factory.to_owned()))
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

/// Copia um `gst::Sample` RGBA para um [`VideoFrame`], respeitando o stride.
pub(crate) fn sample_to_frame(sample: &gst::Sample) -> Option<VideoFrame> {
    let buffer = sample.buffer()?;
    let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, &info).ok()?;
    let (w, h) = (info.width() as usize, info.height() as usize);
    let stride = usize::try_from(*frame.info().stride().first()?).ok()?;
    let src = frame.plane_data(0).ok()?;
    let row = w * 4;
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
