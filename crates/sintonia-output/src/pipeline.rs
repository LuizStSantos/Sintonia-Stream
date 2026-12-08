//! Pipeline de saída: appsrc → encoders → mux → destino.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gst::prelude::*;
use parking_lot::{Condvar, Mutex};
use sintonia_core::settings::{EncoderSettings, RecordingContainer};
use sintonia_core::state::{OutputInfo, OutputState};
use sintonia_core::{AUDIO_FORMAT, VideoFormat, VideoFrame};
use sintonia_mixer::{ProgramSink, ProgramTick};

use crate::encoder::{
    VideoEncoderSpec, build_audio_encoder, build_video_encoder, select_audio_encoder,
    select_video_encoder,
};
use crate::error::{OutputError, OutputResult};

/// Destino de uma saída.
#[derive(Clone, PartialEq, Eq)]
pub enum OutputTarget {
    /// RTMP/RTMPS (URL completa, incluindo a chave).
    Rtmp { url: String },
    /// SRT (URI completa, ex.: `srt://host:9000?streamid=...`).
    Srt { uri: String },
    /// Arquivo local (opcionalmente dividido em partes de `split`).
    File {
        path: PathBuf,
        container: RecordingContainer,
        split: Option<Duration>,
    },
    /// NDI na rede local (sem encoder nosso: o NDI comprime).
    Ndi { name: String },
    /// Placa Blackmagic DeckLink (SDI/HDMI), sem compressão.
    DeckLink {
        /// Número da saída (0 = a primeira).
        device: u32,
        /// Formato da placa (ex.: `1080p30`, `1080i5994`).
        mode: String,
    },
}

impl OutputTarget {
    /// Saída de vídeo sem compressão (não passa pelo encoder H.264).
    pub fn is_raw(&self) -> bool {
        matches!(self, Self::Ndi { .. } | Self::DeckLink { .. })
    }

    /// Transmissão pela rede (RTMP/SRT), em que o muxer anuncia as faixas
    /// logo no começo.
    pub fn is_live_stream(&self) -> bool {
        matches!(self, Self::Rtmp { .. } | Self::Srt { .. })
    }
}

impl std::fmt::Debug for OutputTarget {
    // Nunca imprime URLs completas: podem conter a chave de transmissão.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rtmp { .. } => f.write_str("Rtmp(<oculto>)"),
            Self::Srt { .. } => f.write_str("Srt(<oculto>)"),
            Self::File {
                path,
                container,
                split,
            } => f
                .debug_struct("File")
                .field("path", path)
                .field("container", container)
                .field("split", split)
                .finish(),
            Self::Ndi { name } => f.debug_struct("Ndi").field("name", name).finish(),
            Self::DeckLink { device, mode } => f
                .debug_struct("DeckLink")
                .field("device", device)
                .field("mode", mode)
                .finish(),
        }
    }
}

/// Configuração completa de uma saída.
#[derive(Debug, Clone)]
pub struct OutputConfig {
    pub target: OutputTarget,
    pub encoder: EncoderSettings,
    pub format: VideoFormat,
    /// Texto seguro exibido na UI (URL sem chave, caminho do arquivo...).
    pub detail: String,
}

/// Envolve um `Arc<VideoFrame>` para virar `gst::Buffer` sem cópia.
struct FrameBytes(Arc<VideoFrame>);

impl AsRef<[u8]> for FrameBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

/// Recebe os quadros do mixer e os empurra para os `appsrc`.
///
/// É o objeto registrado no mixer (`Arc<dyn ProgramSink>`); nunca bloqueia.
pub struct OutputFeeder {
    video: gst_app::AppSrc,
    audio: gst_app::AppSrc,
    base_pts: Mutex<Option<Duration>>,
    accepting: AtomicBool,
    /// Quadros que não couberam na fila (rede/encoder lentos).
    dropped: AtomicU64,
    frame_bytes: u64,
    max_bytes: u64,
}

impl std::fmt::Debug for OutputFeeder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputFeeder")
            .field("accepting", &self.accepting.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

fn clock(d: Duration) -> gst::ClockTime {
    gst::ClockTime::from_nseconds(u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

impl ProgramSink for OutputFeeder {
    fn push(&self, tick: &ProgramTick) {
        if !self.accepting.load(Ordering::Acquire) {
            return;
        }
        let base = *self.base_pts.lock().get_or_insert(tick.pts);
        let pts = clock(tick.pts.saturating_sub(base));

        // Fila cheia: o appsrc (leaky) vai descartar este quadro.
        if self.video.current_level_bytes() + self.frame_bytes > self.max_bytes {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        let mut video = gst::Buffer::from_slice(FrameBytes(Arc::clone(&tick.video)));
        if let Some(b) = video.get_mut() {
            b.set_pts(pts);
            b.set_duration(clock(tick.duration));
        }
        // Erros de push (pipeline parando/fila cheia) são tratados pelo bus.
        let _ = self.video.push_buffer(video);

        let samples = tick.audio.len() / AUDIO_FORMAT.channels;
        let bytes: Vec<u8> = tick.audio.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut audio = gst::Buffer::from_mut_slice(bytes);
        if let Some(b) = audio.get_mut() {
            b.set_pts(pts);
            b.set_duration(gst::ClockTime::from_nseconds(
                samples as u64 * 1_000_000_000 / u64::from(AUDIO_FORMAT.sample_rate),
            ));
        }
        let _ = self.audio.push_buffer(audio);
    }
}

#[derive(Debug)]
struct Shared {
    state: Mutex<OutputState>,
    eos: Mutex<bool>,
    eos_cv: Condvar,
    stop: AtomicBool,
}

/// Uma saída em execução.
pub struct OutputPipeline {
    pipeline: gst::Pipeline,
    feeder: Arc<OutputFeeder>,
    shared: Arc<Shared>,
    bus_thread: Option<JoinHandle<()>>,
    detail: String,
    /// Encoder de vídeo (`None` nas saídas sem compressão: NDI e SDI).
    encoder: Option<VideoEncoderSpec>,
    stopped: bool,
    /// Bytes codificados (vídeo + áudio) que saíram dos encoders.
    bytes: Arc<AtomicU64>,
    /// (instante, bytes, kbps) da última medição de taxa.
    rate: Mutex<(Instant, u64, Option<u32>)>,
    frame_duration: Duration,
    /// Gravação em arquivo: caminho e se é dividida em partes.
    file: Option<(std::path::PathBuf, bool)>,
}

impl std::fmt::Debug for OutputPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputPipeline")
            .field("detail", &self.detail)
            .field("encoder", &self.encoder.map(|e| e.factory))
            .finish_non_exhaustive()
    }
}

fn make(factory: &str) -> OutputResult<gst::Element> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| OutputError::MissingElement(factory.to_owned()))
}

fn first_available(factories: &[&str]) -> OutputResult<gst::Element> {
    for f in factories {
        if let Ok(e) = gst::ElementFactory::make(f).build() {
            return Ok(e);
        }
    }
    Err(OutputError::MissingElement(factories.join(" ou ")))
}

/// Final do pipeline: muxer + destino, ou `splitmuxsink` (gravação dividida).
enum Tail {
    Mux(gst::Element, gst::Element),
    Split(gst::Element),
}

/// Caminho com o número da parte (formato do `splitmuxsink`), ex.:
/// `Sintonia 2026-12-01 parte %02d.mp4`.
fn split_location(path: &std::path::Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().replace('%', "%%"))
        .unwrap_or_else(|| "Sintonia".into());
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let dir = path
        .parent()
        .map(|d| d.to_string_lossy().replace('%', "%%"))
        .unwrap_or_default();
    let name = format!("{stem} parte %02d.{ext}");
    if dir.is_empty() {
        name
    } else {
        format!("{dir}{}{name}", std::path::MAIN_SEPARATOR)
    }
}

fn build_tail(target: &OutputTarget) -> OutputResult<Tail> {
    if let OutputTarget::File {
        path,
        container,
        split: Some(every),
    } = target
    {
        let split = make("splitmuxsink")?;
        let muxer = match container {
            RecordingContainer::Mp4 => "mp4mux",
            RecordingContainer::Mkv => "matroskamux",
            RecordingContainer::Mov => "qtmux",
        };
        crate::encoder::set_prop(&split, "muxer-factory", muxer);
        split.set_property("location", split_location(path));
        split.set_property(
            "max-size-time",
            u64::try_from(every.as_nanos()).unwrap_or(u64::MAX),
        );
        crate::encoder::set_prop(&split, "send-keyframe-requests", "true");
        crate::encoder::set_prop(&split, "start-index", "1");
        return Ok(Tail::Split(split));
    }
    let (mux, sink) = build_mux_and_sink(target)?;
    Ok(Tail::Mux(mux, sink))
}

/// Monta muxer + destino conforme o alvo.
fn build_mux_and_sink(target: &OutputTarget) -> OutputResult<(gst::Element, gst::Element)> {
    match target {
        OutputTarget::Rtmp { url } => {
            if url.trim().is_empty() {
                return Err(OutputError::InvalidTarget("URL RTMP vazia".into()));
            }
            let mux = make("flvmux")?;
            mux.set_property("streamable", true);
            let sink = first_available(&["rtmp2sink", "rtmpsink"])?;
            sink.set_property("location", url.as_str());
            Ok((mux, sink))
        }
        OutputTarget::Srt { uri } => {
            if !uri.starts_with("srt://") {
                return Err(OutputError::InvalidTarget(
                    "a URL SRT deve começar com srt://".into(),
                ));
            }
            let mux = make("mpegtsmux")?;
            crate::encoder::set_prop(&mux, "alignment", "7");
            let sink = make("srtsink")?;
            sink.set_property("uri", uri.as_str());
            crate::encoder::set_prop(&sink, "wait-for-connection", "false");
            Ok((mux, sink))
        }
        OutputTarget::Ndi { .. } | OutputTarget::DeckLink { .. } => Err(
            OutputError::InvalidTarget("saída sem compressão não usa muxer".into()),
        ),
        OutputTarget::File {
            path, container, ..
        } => {
            let mux = match container {
                RecordingContainer::Mp4 => make("mp4mux")?,
                RecordingContainer::Mkv => make("matroskamux")?,
                RecordingContainer::Mov => make("qtmux")?,
            };
            let sink = make("filesink")?;
            sink.set_property("location", path.to_string_lossy().as_ref());
            Ok((mux, sink))
        }
    }
}

impl OutputPipeline {
    /// Monta e inicia o pipeline. O chamador deve registrar
    /// [`OutputPipeline::feeder`] no mixer para começar a enviar quadros.
    pub fn start(config: &OutputConfig) -> OutputResult<Self> {
        if config.target.is_raw() {
            return Self::start_raw(config);
        }
        let spec = select_video_encoder(
            config.encoder.hardware,
            config.encoder.preferred_encoder.as_deref(),
        )?;
        match Self::start_with(config, spec) {
            Ok(p) => Ok(p),
            Err(e) if spec.hardware => {
                // Encoder de hardware listado mas indisponível (sem GPU/driver):
                // tenta novamente em software.
                tracing::warn!(
                    encoder = spec.factory,
                    "falha no encoder de hardware ({e}); usando software"
                );
                let sw = select_video_encoder(false, None)?;
                Self::start_with(config, sw)
            }
            Err(e) => Err(e),
        }
    }

    fn start_with(config: &OutputConfig, spec: VideoEncoderSpec) -> OutputResult<Self> {
        let format = config.format;
        let pipeline = gst::Pipeline::with_name("sintonia-output");

        // ---- vídeo
        let video_caps = gst::Caps::builder("video/x-raw")
            .field("format", "RGBA")
            .field("width", i32::try_from(format.width).unwrap_or(1280))
            .field("height", i32::try_from(format.height).unwrap_or(720))
            .field(
                "framerate",
                gst::Fraction::new(
                    i32::try_from(format.fps_num).unwrap_or(30),
                    i32::try_from(format.fps_den).unwrap_or(1),
                ),
            )
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build();
        let video_src = gst_app::AppSrc::builder()
            .name("video_src")
            .caps(&video_caps)
            .format(gst::Format::Time)
            .is_live(true)
            .do_timestamp(false)
            .block(false)
            .max_bytes((format.frame_bytes() * 8) as u64)
            .leaky_type(gst_app::AppLeakyType::Downstream)
            .build();
        let vqueue = make("queue")?;
        let vconvert = make("videoconvert")?;
        // Resolução da predefinição (ex.: 720p num projeto 1080p).
        let (out_w, out_h) = config.encoder.output_size(&format);
        let vscale = if (out_w, out_h) != (format.width, format.height) {
            Some(make("videoscale")?)
        } else {
            None
        };
        let vcaps = make("capsfilter")?;
        vcaps.set_property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("format", spec.input_format)
                .field("width", i32::try_from(out_w).unwrap_or(1280))
                .field("height", i32::try_from(out_h).unwrap_or(720))
                .build(),
        );
        let venc = build_video_encoder(spec, &config.encoder, &format)?;
        let vparse = make("h264parse")?;
        crate::encoder::set_prop(&vparse, "config-interval", "-1");
        let vqueue2 = make("queue")?;

        // ---- áudio
        let audio_caps = gst::Caps::builder("audio/x-raw")
            .field("format", "F32LE")
            .field(
                "rate",
                i32::try_from(AUDIO_FORMAT.sample_rate).unwrap_or(48_000),
            )
            .field(
                "channels",
                i32::try_from(AUDIO_FORMAT.channels).unwrap_or(2),
            )
            .field("layout", "interleaved")
            .build();
        let audio_src = gst_app::AppSrc::builder()
            .name("audio_src")
            .caps(&audio_caps)
            .format(gst::Format::Time)
            .is_live(true)
            .do_timestamp(false)
            .block(false)
            .max_bytes(u64::from(AUDIO_FORMAT.sample_rate) * 2 * 4)
            .leaky_type(gst_app::AppLeakyType::Downstream)
            .build();
        let aqueue = make("queue")?;
        let aconvert = make("audioconvert")?;
        let aresample = make("audioresample")?;
        let aspec = select_audio_encoder()?;
        let aenc = build_audio_encoder(aspec, &config.encoder)?;
        let aparse = make("aacparse")?;
        let aqueue2 = make("queue")?;

        let tail = build_tail(&config.target)?;

        let video_src_el = video_src.clone().upcast::<gst::Element>();
        let audio_src_el = audio_src.clone().upcast::<gst::Element>();
        let mut video_chain: Vec<&gst::Element> = vec![&video_src_el, &vqueue, &vconvert];
        if let Some(s) = &vscale {
            video_chain.push(s);
        }
        video_chain.extend([&vcaps, &venc, &vparse, &vqueue2]);
        let audio_chain = [
            &audio_src_el,
            &aqueue,
            &aconvert,
            &aresample,
            &aenc,
            &aparse,
            &aqueue2,
        ];
        pipeline.add_many(video_chain.iter().copied())?;
        pipeline.add_many(audio_chain)?;
        gst::Element::link_many(video_chain.iter().copied())?;
        gst::Element::link_many(audio_chain)?;
        match &tail {
            Tail::Mux(mux, sink) => {
                pipeline.add_many([mux, sink])?;
                vqueue2.link(mux)?;
                aqueue2.link(mux)?;
                mux.link(sink)?;
                if config.target.is_live_stream() {
                    video_waits_for_audio(&vqueue2, &aqueue2);
                }
            }
            Tail::Split(split) => {
                pipeline.add(split)?;
                link_request(&vqueue2, split, "video")?;
                link_request(&aqueue2, split, "audio_%u")?;
            }
        }

        // Conta os bytes codificados para medir a taxa real de envio.
        let bytes = Arc::new(AtomicU64::new(0));
        for parser in [&vparse, &aparse] {
            if let Some(pad) = parser.static_pad("src") {
                let bytes = Arc::clone(&bytes);
                pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                    if let Some(buffer) = info.buffer() {
                        bytes.fetch_add(buffer.size() as u64, Ordering::Relaxed);
                    }
                    gst::PadProbeReturn::Ok
                });
            }
        }

        let shared = Arc::new(Shared {
            state: Mutex::new(OutputState::Starting),
            eos: Mutex::new(false),
            eos_cv: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let bus = pipeline
            .bus()
            .ok_or_else(|| OutputError::Gst("pipeline sem bus".into()))?;
        let bus_thread = {
            let shared = Arc::clone(&shared);
            let weak = pipeline.downgrade();
            thread::Builder::new()
                .name("output-bus".into())
                .spawn(move || bus_loop(&bus, &weak, &shared))
                .map_err(|e| OutputError::Gst(format!("thread do bus: {e}")))?
        };

        let frame_bytes = format.frame_bytes() as u64;
        let feeder = Arc::new(OutputFeeder {
            video: video_src,
            audio: audio_src,
            base_pts: Mutex::new(None),
            accepting: AtomicBool::new(true),
            dropped: AtomicU64::new(0),
            frame_bytes,
            max_bytes: frame_bytes * 8,
        });

        let mut this = Self {
            pipeline,
            feeder,
            shared,
            bus_thread: Some(bus_thread),
            detail: config.detail.clone(),
            encoder: Some(spec),
            stopped: false,
            bytes,
            rate: Mutex::new((Instant::now(), 0, None)),
            frame_duration: format.frame_duration(),
            file: match &config.target {
                OutputTarget::File { path, split, .. } => Some((path.clone(), split.is_some())),
                _ => None,
            },
        };
        if let Err(e) = this.pipeline.set_state(gst::State::Playing) {
            this.shutdown(Duration::ZERO);
            return Err(e.into());
        }
        tracing::info!(
            target = ?config.target,
            video_encoder = spec.factory,
            audio_encoder = aspec.factory,
            "saída iniciada"
        );
        Ok(this)
    }

    /// Saída sem compressão: NDI (`ndisinkcombiner` + `ndisink`) ou placa
    /// DeckLink (`decklinkvideosink` + `decklinkaudiosink`).
    fn start_raw(config: &OutputConfig) -> OutputResult<Self> {
        let format = config.format;
        let pipeline = gst::Pipeline::with_name("sintonia-externa");
        let (video_src, audio_src) = raw_sources(&format);
        let video_src_el = video_src.clone().upcast::<gst::Element>();
        let audio_src_el = audio_src.clone().upcast::<gst::Element>();

        // Filas que descartam o excesso: a saída ao vivo nunca acumula atraso.
        let vqueue = make("queue")?;
        crate::encoder::set_prop(&vqueue, "leaky", "downstream");
        vqueue.set_property("max-size-buffers", 3u32);
        vqueue.set_property("max-size-bytes", 0u32);
        vqueue.set_property("max-size-time", 0u64);
        let aqueue = make("queue")?;
        crate::encoder::set_prop(&aqueue, "leaky", "downstream");
        let vconvert = make("videoconvert")?;
        let aconvert = make("audioconvert")?;
        let aresample = make("audioresample")?;

        match &config.target {
            OutputTarget::Ndi { name } => {
                if name.trim().is_empty() {
                    return Err(OutputError::InvalidTarget(
                        "dê um nome para a saída NDI".into(),
                    ));
                }
                let vcaps = make("capsfilter")?;
                vcaps.set_property(
                    "caps",
                    gst::Caps::builder("video/x-raw")
                        .field("format", "UYVY")
                        .build(),
                );
                let combiner = make("ndisinkcombiner")?;
                let sink = make("ndisink")?;
                sink.set_property("ndi-name", name.trim());
                let video = [&video_src_el, &vqueue, &vconvert, &vcaps];
                let audio = [&audio_src_el, &aqueue, &aconvert, &aresample];
                pipeline.add_many(video)?;
                pipeline.add_many(audio)?;
                pipeline.add_many([&combiner, &sink])?;
                gst::Element::link_many(video)?;
                gst::Element::link_many(audio)?;
                vcaps.link_pads(Some("src"), &combiner, Some("video"))?;
                link_request(&aresample, &combiner, "audio")?;
                combiner.link(&sink)?;
            }
            OutputTarget::DeckLink { device, mode } => {
                let (w, h, num, den) = sintonia_core::settings::sdi_mode_geometry(mode);
                let interlaced = mode.contains('i');
                let scale = make("videoscale")?;
                let rate = make("videorate")?;
                crate::encoder::set_prop(&rate, "drop-only", "false");
                // Entrelaçado (1080i): quadros progressivos no dobro da cadência
                // viram campos no `interlace`.
                let (pnum, pden) = if interlaced {
                    (num * 2, den)
                } else {
                    (num, den)
                };
                let vcaps = make("capsfilter")?;
                vcaps.set_property(
                    "caps",
                    gst::Caps::builder("video/x-raw")
                        .field("format", "UYVY")
                        .field("width", i32::try_from(w).unwrap_or(1920))
                        .field("height", i32::try_from(h).unwrap_or(1080))
                        .field(
                            "framerate",
                            gst::Fraction::new(
                                i32::try_from(pnum).unwrap_or(30),
                                i32::try_from(pden).unwrap_or(1),
                            ),
                        )
                        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                        .build(),
                );
                let interlace = if interlaced {
                    let e = make("interlace")?;
                    crate::encoder::set_prop(&e, "field-pattern", "1:1");
                    crate::encoder::set_prop(&e, "top-field-first", "true");
                    Some(e)
                } else {
                    None
                };
                let vsink = make("decklinkvideosink")?;
                crate::encoder::set_prop(&vsink, "mode", mode);
                crate::encoder::set_prop(&vsink, "video-format", "8bit-yuv");
                vsink.set_property("device-number", i32::try_from(*device).unwrap_or(0));
                let acaps = make("capsfilter")?;
                acaps.set_property(
                    "caps",
                    gst::Caps::builder("audio/x-raw")
                        .field("format", "S32LE")
                        .field("rate", 48_000i32)
                        .field("channels", 2i32)
                        .build(),
                );
                let asink = make("decklinkaudiosink")?;
                asink.set_property("device-number", i32::try_from(*device).unwrap_or(0));
                let mut video: Vec<&gst::Element> =
                    vec![&video_src_el, &vqueue, &vconvert, &scale, &rate, &vcaps];
                if let Some(i) = &interlace {
                    video.push(i);
                }
                video.push(&vsink);
                let audio = [
                    &audio_src_el,
                    &aqueue,
                    &aconvert,
                    &aresample,
                    &acaps,
                    &asink,
                ];
                pipeline.add_many(video.iter().copied())?;
                pipeline.add_many(audio)?;
                gst::Element::link_many(video.iter().copied())?;
                gst::Element::link_many(audio)?;
            }
            _ => {
                return Err(OutputError::InvalidTarget(
                    "alvo não é uma saída sem compressão".into(),
                ));
            }
        }

        let shared = Arc::new(Shared {
            state: Mutex::new(OutputState::Starting),
            eos: Mutex::new(false),
            eos_cv: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let bus = pipeline
            .bus()
            .ok_or_else(|| OutputError::Gst("pipeline sem bus".into()))?;
        let bus_thread = {
            let shared = Arc::clone(&shared);
            let weak = pipeline.downgrade();
            thread::Builder::new()
                .name("output-bus".into())
                .spawn(move || bus_loop(&bus, &weak, &shared))
                .map_err(|e| OutputError::Gst(format!("thread do bus: {e}")))?
        };
        let frame_bytes = format.frame_bytes() as u64;
        let feeder = Arc::new(OutputFeeder {
            video: video_src,
            audio: audio_src,
            base_pts: Mutex::new(None),
            accepting: AtomicBool::new(true),
            dropped: AtomicU64::new(0),
            frame_bytes,
            max_bytes: frame_bytes * 4,
        });
        let mut this = Self {
            pipeline,
            feeder,
            shared,
            bus_thread: Some(bus_thread),
            detail: config.detail.clone(),
            encoder: None,
            stopped: false,
            bytes: Arc::new(AtomicU64::new(0)),
            rate: Mutex::new((Instant::now(), 0, None)),
            frame_duration: format.frame_duration(),
            file: None,
        };
        if let Err(e) = this.pipeline.set_state(gst::State::Playing) {
            this.shutdown(Duration::ZERO);
            return Err(e.into());
        }
        tracing::info!(detail = %config.detail, "saída externa iniciada");
        Ok(this)
    }

    /// Objeto a ser registrado no mixer.
    pub fn feeder(&self) -> Arc<OutputFeeder> {
        Arc::clone(&self.feeder)
    }

    pub fn state(&self) -> OutputState {
        self.shared.state.lock().clone()
    }

    /// Encoder de vídeo em uso (`None` em NDI/SDI).
    pub fn encoder(&self) -> Option<VideoEncoderSpec> {
        self.encoder
    }

    /// Taxa de envio medida (kbps), atualizada a cada segundo.
    fn bitrate_kbps(&self) -> Option<u32> {
        let mut rate = self.rate.lock();
        let elapsed = rate.0.elapsed();
        if elapsed >= Duration::from_secs(1) {
            let total = self.bytes.load(Ordering::Relaxed);
            let kbps = (total.saturating_sub(rate.1) as f64 * 8.0 / 1000.0 / elapsed.as_secs_f64())
                .round() as u32;
            *rate = (Instant::now(), total, Some(kbps));
        }
        rate.2
    }

    pub fn info(&self) -> OutputInfo {
        let level = self.feeder.video.current_level_bytes();
        let queued = level as f32 / self.feeder.frame_bytes.max(1) as f32;
        let running = matches!(self.state(), OutputState::Running { .. });
        OutputInfo {
            state: self.state(),
            detail: self.detail.clone(),
            encoder: self.encoder.map(|e| e.label.to_owned()),
            bitrate_kbps: if running { self.bitrate_kbps() } else { None },
            dropped_frames: self.feeder.dropped.load(Ordering::Relaxed),
            queue_seconds: running.then_some(queued * self.frame_duration.as_secs_f32()),
            note: None,
        }
    }

    /// Para a saída de forma limpa: envia EOS (finaliza o arquivo/stream),
    /// aguarda até `timeout` e libera o pipeline.
    pub fn stop(&mut self, timeout: Duration) {
        self.shutdown(timeout);
    }

    /// Arquivos que a gravação gerou (as partes, se dividida), na ordem. Vazio
    /// para transmissões e saídas sem arquivo. Lê a pasta: chame depois de `stop`.
    pub fn output_files(&self) -> Vec<std::path::PathBuf> {
        let Some((path, split)) = &self.file else {
            return Vec::new();
        };
        if !split {
            return if path.exists() {
                vec![path.clone()]
            } else {
                Vec::new()
            };
        }
        // Partes: "{nome} parte 00.{ext}", "{nome} parte 01.{ext}"...
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        let prefix = format!("{stem} parte ");
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        let mut parts: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        name.starts_with(&prefix) && name.ends_with(&format!(".{ext}"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        parts.sort();
        parts
    }

    fn shutdown(&mut self, timeout: Duration) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.feeder.accepting.store(false, Ordering::Release);
        let had_error = matches!(self.state(), OutputState::Error(_));
        if !had_error {
            *self.shared.state.lock() = OutputState::Stopping;
        }
        if !timeout.is_zero() && !had_error {
            let _ = self.feeder.video.end_of_stream();
            let _ = self.feeder.audio.end_of_stream();
            let deadline = Instant::now() + timeout;
            let mut eos = self.shared.eos.lock();
            while !*eos {
                if self
                    .shared
                    .eos_cv
                    .wait_until(&mut eos, deadline)
                    .timed_out()
                {
                    tracing::warn!("timeout aguardando EOS da saída");
                    break;
                }
            }
        }
        let _ = self.pipeline.set_state(gst::State::Null);
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.bus_thread.take() {
            let _ = t.join();
        }
        let mut st = self.shared.state.lock();
        if !matches!(*st, OutputState::Error(_)) {
            *st = OutputState::Idle;
        }
        tracing::info!(detail = %self.detail, "saída finalizada");
    }
}

impl Drop for OutputPipeline {
    fn drop(&mut self) {
        self.shutdown(Duration::from_secs(3));
    }
}

/// `appsrc` de vídeo (RGBA do projeto) e de áudio (F32 48 kHz estéreo) ao vivo.
fn raw_sources(format: &VideoFormat) -> (gst_app::AppSrc, gst_app::AppSrc) {
    let video_caps = gst::Caps::builder("video/x-raw")
        .field("format", "RGBA")
        .field("width", i32::try_from(format.width).unwrap_or(1280))
        .field("height", i32::try_from(format.height).unwrap_or(720))
        .field(
            "framerate",
            gst::Fraction::new(
                i32::try_from(format.fps_num).unwrap_or(30),
                i32::try_from(format.fps_den).unwrap_or(1),
            ),
        )
        .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
        .build();
    let video = gst_app::AppSrc::builder()
        .name("video_src")
        .caps(&video_caps)
        .format(gst::Format::Time)
        .is_live(true)
        .do_timestamp(false)
        .block(false)
        .max_bytes((format.frame_bytes() * 4) as u64)
        .leaky_type(gst_app::AppLeakyType::Downstream)
        .build();
    let audio_caps = gst::Caps::builder("audio/x-raw")
        .field("format", "F32LE")
        .field(
            "rate",
            i32::try_from(AUDIO_FORMAT.sample_rate).unwrap_or(48_000),
        )
        .field(
            "channels",
            i32::try_from(AUDIO_FORMAT.channels).unwrap_or(2),
        )
        .field("layout", "interleaved")
        .build();
    let audio = gst_app::AppSrc::builder()
        .name("audio_src")
        .caps(&audio_caps)
        .format(gst::Format::Time)
        .is_live(true)
        .do_timestamp(false)
        .block(false)
        .max_bytes(u64::from(AUDIO_FORMAT.sample_rate) * 2 * 4)
        .leaky_type(gst_app::AppLeakyType::Downstream)
        .build();
    (video, audio)
}

/// Quanto o vídeo espera o primeiro áudio codificado antes de entrar no muxer.
const AUDIO_GATE_TIMEOUT: Duration = Duration::from_secs(2);

/// Segura o primeiro quadro de vídeo até o primeiro áudio codificado chegar
/// ao muxer (ou [`AUDIO_GATE_TIMEOUT`]). Sem isso, num computador em que o
/// AAC demora a sair, o `mpegtsmux` anuncia o programa só com o vídeo e o
/// servidor (MediaMTX, por exemplo) descarta o áudio como "faixa não
/// declarada". Só na transmissão; quem espera é a thread da fila de vídeo.
fn video_waits_for_audio(video_queue: &gst::Element, audio_queue: &gst::Element) {
    let (Some(video_pad), Some(audio_pad)) =
        (video_queue.static_pad("src"), audio_queue.static_pad("src"))
    else {
        return;
    };
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    {
        let gate = Arc::clone(&gate);
        // Os eventos fixos (caps) já foram ao muxer quando o 1º buffer passa.
        audio_pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            *gate.0.lock() = true;
            gate.1.notify_all();
            gst::PadProbeReturn::Remove
        });
    }
    video_pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        let mut ready = gate.0.lock();
        if !*ready {
            let timed_out = gate.1.wait_for(&mut ready, AUDIO_GATE_TIMEOUT).timed_out();
            if timed_out && !*ready {
                tracing::warn!("o áudio não chegou ao muxer em 2 s; transmitindo o vídeo assim");
            }
        }
        gst::PadProbeReturn::Remove
    });
}

/// Liga `src` a um pad de requisição do elemento `dst` (ex.: `splitmuxsink`).
fn link_request(src: &gst::Element, dst: &gst::Element, template: &str) -> OutputResult<()> {
    let sink_pad = dst
        .request_pad_simple(template)
        .ok_or_else(|| OutputError::Gst(format!("pad '{template}' indisponível")))?;
    let src_pad = src
        .static_pad("src")
        .ok_or_else(|| OutputError::Gst("elemento sem pad 'src'".into()))?;
    src_pad
        .link(&sink_pad)
        .map(|_| ())
        .map_err(|e| OutputError::Gst(format!("falha ao ligar pads: {e:?}")))
}

fn bus_loop(bus: &gst::Bus, pipeline: &gst::glib::WeakRef<gst::Pipeline>, shared: &Shared) {
    use gst::MessageView;

    while !shared.stop.load(Ordering::Acquire) {
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(100)) else {
            continue;
        };
        match msg.view() {
            MessageView::Eos(_) => {
                *shared.eos.lock() = true;
                shared.eos_cv.notify_all();
            }
            MessageView::Error(err) => {
                let text = err.error().to_string();
                tracing::error!(debug = ?err.debug(), "erro na saída: {text}");
                // Guarda o PRIMEIRO erro (o mais útil, ex.: "Connection refused");
                // os seguintes costumam ser consequência dele.
                let mut st = shared.state.lock();
                if !matches!(*st, OutputState::Error(_)) {
                    *st = OutputState::Error(text);
                }
                drop(st);
                *shared.eos.lock() = true;
                shared.eos_cv.notify_all();
            }
            MessageView::StateChanged(sc) => {
                let is_pipeline = pipeline
                    .upgrade()
                    .is_some_and(|p| msg.src() == Some(p.upcast_ref::<gst::Object>()));
                if is_pipeline && sc.current() == gst::State::Playing {
                    let mut st = shared.state.lock();
                    if matches!(*st, OutputState::Starting) {
                        *st = OutputState::Running {
                            since: Instant::now(),
                        };
                    }
                }
            }
            _ => {}
        }
    }
}
