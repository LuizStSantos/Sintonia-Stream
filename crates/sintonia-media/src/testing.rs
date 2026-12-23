//! Geração de mídia sintética para testes (feature `test-utils`).

use std::path::Path;
use std::time::Duration;

use gst::prelude::*;

use crate::error::{MediaError, MediaResult};
use crate::util::make;

/// Gera um clipe MKV (vídeo I420 + áudio PCM, sem compressão) com barras
/// SMPTE e um tom de 440 Hz. Usa apenas plugins "base" e "good", presentes
/// em qualquer instalação do GStreamer.
pub fn write_test_clip(
    path: &Path,
    duration: Duration,
    width: u32,
    height: u32,
) -> MediaResult<()> {
    crate::init()?;
    let fps = 30u32;
    let frames = (duration.as_secs_f64() * f64::from(fps)).round() as i32;
    let audio_buffers = (duration.as_secs_f64() * 30.0).round() as i32; // 1600 amostras = 1/30 s

    let pipeline = gst::Pipeline::new();
    let vsrc = make("videotestsrc")?;
    vsrc.set_property("num-buffers", frames);
    vsrc.set_property_from_str("pattern", "smpte");
    let vcaps = make("capsfilter")?;
    vcaps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("format", "I420")
            .field("width", i32::try_from(width).unwrap_or(320))
            .field("height", i32::try_from(height).unwrap_or(240))
            .field("framerate", gst::Fraction::new(fps as i32, 1))
            .build(),
    );
    let vqueue = make("queue")?;

    let asrc = make("audiotestsrc")?;
    asrc.set_property("num-buffers", audio_buffers);
    asrc.set_property("samplesperbuffer", 1600i32);
    asrc.set_property("freq", 440.0f64);
    asrc.set_property("volume", 0.5f64);
    let acaps = make("capsfilter")?;
    acaps.set_property(
        "caps",
        gst::Caps::builder("audio/x-raw")
            .field("format", "S16LE")
            .field("rate", 48_000i32)
            .field("channels", 2i32)
            .field("layout", "interleaved")
            .build(),
    );
    let aqueue = make("queue")?;

    let mux = make("matroskamux")?;
    let sink = make("filesink")?;
    sink.set_property("location", path.to_string_lossy().as_ref());

    pipeline.add_many([&vsrc, &vcaps, &vqueue, &asrc, &acaps, &aqueue, &mux, &sink])?;
    gst::Element::link_many([&vsrc, &vcaps, &vqueue, &mux])?;
    gst::Element::link_many([&asrc, &acaps, &aqueue, &mux])?;
    mux.link(&sink)?;
    run_to_eos(&pipeline)
}

/// Gera um clipe MKV entrelaçado (vídeo I420 sem compressão, 30 quadros por
/// segundo com dois campos cada, o de cima primeiro), só com vídeo: barras
/// SMPTE paradas, como `write_test_clip`. O `interlace` tece dois quadros de
/// 60p num só.
pub fn write_interlaced_clip(
    path: &Path,
    duration: Duration,
    width: u32,
    height: u32,
) -> MediaResult<()> {
    crate::init()?;
    let fields = (duration.as_secs_f64() * 60.0).round() as i32;
    let pipeline = gst::Pipeline::new();
    let src = make("videotestsrc")?;
    src.set_property("num-buffers", fields);
    src.set_property_from_str("pattern", "smpte");
    let caps = make("capsfilter")?;
    caps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("format", "I420")
            .field("width", i32::try_from(width).unwrap_or(320))
            .field("height", i32::try_from(height).unwrap_or(240))
            .field("framerate", gst::Fraction::new(60, 1))
            .build(),
    );
    let interlace = make("interlace")?;
    interlace.set_property_from_str("field-pattern", "1:1");
    interlace.set_property("top-field-first", true);
    let mux = make("matroskamux")?;
    let sink = make("filesink")?;
    sink.set_property("location", path.to_string_lossy().as_ref());
    pipeline.add_many([&src, &caps, &interlace, &mux, &sink])?;
    gst::Element::link_many([&src, &caps, &interlace, &mux, &sink])?;
    run_to_eos(&pipeline)
}

/// Gera uma imagem com o padrão `pattern` do `videotestsrc` (ex.: "ball", "smpte"):
/// JPEG se a extensão for `.jpg`/`.jpeg` (qualquer caixa), senão PNG.
pub fn write_test_image(path: &Path, width: u32, height: u32, pattern: &str) -> MediaResult<()> {
    crate::init()?;
    let pipeline = gst::Pipeline::new();
    let src = make("videotestsrc")?;
    src.set_property("num-buffers", 1i32);
    src.set_property_from_str("pattern", pattern);
    let caps = make("capsfilter")?;
    caps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("width", i32::try_from(width).unwrap_or(320))
            .field("height", i32::try_from(height).unwrap_or(240))
            .build(),
    );
    let convert = make("videoconvert")?;
    let jpeg = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"));
    let enc = make(if jpeg { "jpegenc" } else { "pngenc" })?;
    let sink = make("filesink")?;
    sink.set_property("location", path.to_string_lossy().as_ref());
    pipeline.add_many([&src, &caps, &convert, &enc, &sink])?;
    gst::Element::link_many([&src, &caps, &convert, &enc, &sink])?;
    run_to_eos(&pipeline)
}

fn run_to_eos(pipeline: &gst::Pipeline) -> MediaResult<()> {
    let bus = pipeline
        .bus()
        .ok_or_else(|| MediaError::Gst("pipeline sem bus".into()))?;
    pipeline.set_state(gst::State::Playing)?;
    let result = loop {
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_seconds(20)) else {
            break Err(MediaError::Gst("timeout gerando mídia de teste".into()));
        };
        match msg.view() {
            gst::MessageView::Eos(_) => break Ok(()),
            gst::MessageView::Error(e) => break Err(MediaError::Gst(e.error().to_string())),
            _ => {}
        }
    };
    pipeline.set_state(gst::State::Null)?;
    result
}
