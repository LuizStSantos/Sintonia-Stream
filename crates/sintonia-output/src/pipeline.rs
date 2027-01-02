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
use sintonia_core::{
    AUDIO_FORMAT, VideoFormat, VideoFrame, YuvFormat, YuvFrame, YuvLayout, YuvMatrix,
};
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
    /// NDI na rede local (sem encoder nosso: o NDI comprime), no tamanho e
    /// na cadência pedidos (iguais ao projeto = sem escala).
    Ndi {
        name: String,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
    },
    /// Placa Blackmagic DeckLink (SDI/HDMI), sem compressão.
    DeckLink {
        /// Número da saída (0 = a primeira); vale sem `persistent_id`.
        device: u32,
        /// Identificação permanente do conector (DeckLink Duo/Quad), se houver.
        persistent_id: Option<i64>,
        /// Formato da placa (ex.: `1080p30`, `1080i5994`, `2160p2997`).
        mode: String,
        /// 10 bits (v210) em vez de 8.
        ten_bit: bool,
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
            Self::Ndi {
                name,
                width,
                height,
                fps_num,
                fps_den,
            } => f
                .debug_struct("Ndi")
                .field("name", name)
                .field("size", &(width, height))
                .field("fps", &(fps_num, fps_den))
                .finish(),
            Self::DeckLink {
                device,
                persistent_id,
                mode,
                ten_bit,
            } => f
                .debug_struct("DeckLink")
                .field("device", device)
                .field("persistent_id", persistent_id)
                .field("mode", mode)
                .field("ten_bit", ten_bit)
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

/// Envolve um `Arc<YuvFrame>` para virar `gst::Buffer` sem cópia.
struct YuvBytes(Arc<YuvFrame>);

impl AsRef<[u8]> for YuvBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

/// Quadros na fila do vídeo das saídas com encoder, no máximo (RGBA ou YUV).
const MAX_QUEUED: u64 = 8;
/// Quadros na fila do NDI e do SDI: ao vivo, sem acumular atraso.
const RAW_QUEUED: u64 = 4;

/// Formato dos quadros que estão indo para o `appsrc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    Rgba,
    Yuv(YuvFormat),
}

/// Caps YUV do projeto, com a colorimetria da conversão.
fn yuv_caps(format: &VideoFormat, yuv: YuvFormat) -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field("format", yuv.layout.gst_format())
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
        .field("colorimetry", yuv.matrix.colorimetry())
        .build()
}

/// Recebe os quadros do mixer e os empurra para os `appsrc`.
///
/// É o objeto registrado no mixer (`Arc<dyn ProgramSink>`); nunca bloqueia.
/// Cada saída pede o formato dela (NV12 nos encoders, UYVY no NDI e no SDI,
/// v210 no SDI de 10 bits): com o mixer na placa de vídeo, o quadro já chega
/// convertido e o `videoconvert` só passa adiante (sem gastar processador).
/// Sem ele (mixer no processador), vai RGBA, como sempre; os caps do `appsrc`
/// trocam junto.
pub struct OutputFeeder {
    video: gst_app::AppSrc,
    audio: gst_app::AppSrc,
    base_pts: Mutex<Option<Duration>>,
    accepting: AtomicBool,
    /// Quadros que não couberam na fila (rede/encoder lentos).
    dropped: AtomicU64,
    frame_bytes: u64,
    max_bytes: u64,
    max_buffers: u64,
    format: VideoFormat,
    /// O formato que esta saída pede à placa.
    yuv: Option<YuvFormat>,
    rgba_caps: gst::Caps,
    sent: Mutex<Sent>,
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

        let yuv = tick.yuv.as_ref().filter(|f| {
            Some(f.format()) == self.yuv
                && (f.width(), f.height()) == (self.format.width, self.format.height)
        });
        let kind = yuv.map_or(Sent::Rgba, |f| Sent::Yuv(f.format()));
        {
            // Troca de formato (mixer foi para a placa ou voltou): os caps
            // novos entram na fila do appsrc antes do quadro.
            let mut sent = self.sent.lock();
            if *sent != kind {
                let caps = match kind {
                    Sent::Rgba => self.rgba_caps.clone(),
                    Sent::Yuv(yuv) => yuv_caps(&self.format, yuv),
                };
                self.video.set_caps(Some(&caps));
                *sent = kind;
            }
        }
        let size = yuv.map_or(self.frame_bytes, |f| f.data().len() as u64);

        // Fila cheia: o appsrc (leaky) vai descartar este quadro.
        if self.video.current_level_bytes() + size > self.max_bytes
            || self.video.current_level_buffers() >= self.max_buffers
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        let mut video = match yuv {
            Some(f) => gst::Buffer::from_slice(YuvBytes(Arc::clone(f))),
            None => gst::Buffer::from_slice(FrameBytes(Arc::clone(&tick.video))),
        };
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

    fn wants_yuv(&self) -> Option<YuvFormat> {
        self.yuv
    }
}

struct Shared {
    state: Mutex<OutputState>,
    eos: Mutex<bool>,
    eos_cv: Condvar,
    stop: AtomicBool,
    /// Endereço de transmissão (com a chave): sai das mensagens de erro antes
    /// de ir para o log e a tela.
    secret_url: Option<String>,
    /// Enquanto a saída existir, o endereço sai também dos avisos do GStreamer.
    _url_in_use: Option<sintonia_core::redact::UrlInUse>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Nunca o endereço (tem a chave).
        f.debug_struct("Shared")
            .field("state", &*self.state.lock())
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn new(target: &OutputTarget) -> Self {
        let secret_url = match target {
            OutputTarget::Rtmp { url } => Some(url.clone()),
            OutputTarget::Srt { uri } => Some(uri.clone()),
            _ => None,
        };
        Self {
            state: Mutex::new(OutputState::Starting),
            eos: Mutex::new(false),
            eos_cv: Condvar::new(),
            stop: AtomicBool::new(false),
            _url_in_use: secret_url
                .as_deref()
                .and_then(sintonia_core::redact::url_in_use),
            secret_url,
        }
    }

    /// Texto sem o endereço da transmissão nem as partes secretas dele.
    fn clean(&self, text: &str) -> String {
        match &self.secret_url {
            Some(url) => sintonia_core::redact::hide_url_secrets(text, url),
            None => text.to_owned(),
        }
    }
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

/// Quanto o `flvmux` espera o áudio antes de soltar o vídeo do mesmo instante.
const FLV_AUDIO_WAIT: Duration = Duration::from_millis(300);

/// O FLV não aceita tempo voltando **entre** áudio e vídeo (`flvmux`:
/// `mux->last_dts`, "Got backwards dts!"). O AAC sai ~1 pacote (21 ms) depois
/// do vídeo do mesmo instante; sem espera, o muxer (ao vivo, latência 0) solta
/// o vídeo antes, e cada pacote de áudio chega "atrasado": o flvmux avisa
/// (~15 linhas/s no log com NVENC) e empurra o tempo do áudio. Com a espera
/// (`latency` do agregador), ele intercala pela ordem certa.
fn wait_for_late_audio(mux: &gst::Element) {
    if mux.find_property("latency").is_some() {
        mux.set_property(
            "latency",
            u64::try_from(FLV_AUDIO_WAIT.as_nanos()).unwrap_or(300_000_000),
        );
    }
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
            wait_for_late_audio(&mux);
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

/// O YUV da saída NDI: UYVY na cor que o GStreamer usaria no tamanho do
/// projeto (a conversão vem antes da escala).
fn ndi_yuv(project: &VideoFormat) -> YuvFormat {
    YuvFormat::new(
        YuvLayout::Uyvy,
        YuvMatrix::gstreamer_default(project.height),
    )
}

/// O YUV da saída SDI: UYVY (ou v210 em 10 bits) na cor que a placa
/// Blackmagic pede para o formato (SD BT.601, HD BT.709, 4K BT.2020).
fn sdi_yuv(m: &sintonia_core::sdi::SdiMode, ten_bit: bool) -> YuvFormat {
    let layout = if ten_bit {
        YuvLayout::V210
    } else {
        YuvLayout::Uyvy
    };
    YuvFormat::new(layout, YuvMatrix::gstreamer_default(m.height))
}

/// Depois do `videoconvert`: escala, cadência e formato de pixel do modo da
/// placa, e o `interlace` nos entrelaçados (1080i, SD). Para 4K, a conversão
/// e a escala usam várias threads (senão não fecham 60 quadros por segundo).
fn sdi_video_chain(
    m: &sintonia_core::sdi::SdiMode,
    ten_bit: bool,
    convert: &gst::Element,
) -> OutputResult<Vec<gst::Element>> {
    let int = |v: u32, fallback: i32| i32::try_from(v).unwrap_or(fallback);
    let threads = if m.width >= 3840 {
        std::thread::available_parallelism()
            .map_or(4, |n| n.get().min(8))
            .to_string()
    } else {
        "1".into()
    };
    crate::encoder::set_prop(convert, "n-threads", &threads);
    let scale = make("videoscale")?;
    crate::encoder::set_prop(&scale, "n-threads", &threads);
    let rate = make("videorate")?;
    crate::encoder::set_prop(&rate, "drop-only", "false");
    // Entrelaçado: quadros progressivos no dobro da cadência viram campos.
    let (num, den) = if m.interlaced {
        (m.fps_num * 2, m.fps_den)
    } else {
        (m.fps_num, m.fps_den)
    };
    let caps = make("capsfilter")?;
    caps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("format", sdi_yuv(m, ten_bit).layout.gst_format())
            .field("colorimetry", sdi_yuv(m, ten_bit).matrix.colorimetry())
            .field("width", int(m.width, 1920))
            .field("height", int(m.height, 1080))
            .field("framerate", gst::Fraction::new(int(num, 30), int(den, 1)))
            // SD tem pixel retangular: o `videoscale` põe as bordas para manter
            // a proporção da imagem.
            .field(
                "pixel-aspect-ratio",
                gst::Fraction::new(int(m.par.0, 1), int(m.par.1, 1)),
            )
            .build(),
    );
    let mut chain = vec![scale, rate, caps];
    if m.interlaced {
        let e = make("interlace")?;
        crate::encoder::set_prop(&e, "field-pattern", "1:1");
        crate::encoder::set_prop(
            &e,
            "top-field-first",
            if m.top_field_first { "true" } else { "false" },
        );
        chain.push(e);
    }
    Ok(chain)
}

/// Vídeo da saída NDI: UYVY no tamanho e na cadência pedidos (escala e troca
/// de cadência só quando diferem do projeto).
fn ndi_video_chain(
    project: &VideoFormat,
    size: (u32, u32),
    rate: (u32, u32),
    convert: &gst::Element,
) -> OutputResult<Vec<gst::Element>> {
    let int = |v: u32, fallback: i32| i32::try_from(v).unwrap_or(fallback);
    let threads = if project.width >= 3840 {
        std::thread::available_parallelism()
            .map_or(4, |n| n.get().min(8))
            .to_string()
    } else {
        "1".into()
    };
    crate::encoder::set_prop(convert, "n-threads", &threads);
    let (w, h) = if size.0 == 0 || size.1 == 0 {
        (project.width, project.height)
    } else {
        size
    };
    let (num, den) = if rate.0 == 0 || rate.1 == 0 {
        (project.fps_num, project.fps_den)
    } else {
        rate
    };
    let mut chain = Vec::new();
    if (w, h) != (project.width, project.height) {
        let scale = make("videoscale")?;
        crate::encoder::set_prop(&scale, "n-threads", &threads);
        chain.push(scale);
    }
    if (num, den) != (project.fps_num, project.fps_den) {
        let videorate = make("videorate")?;
        crate::encoder::set_prop(&videorate, "drop-only", "false");
        chain.push(videorate);
    }
    let caps = make("capsfilter")?;
    caps.set_property(
        "caps",
        gst::Caps::builder("video/x-raw")
            .field("format", "UYVY")
            .field("colorimetry", ndi_yuv(project).matrix.colorimetry())
            .field("width", int(w, 1920))
            .field("height", int(h, 1080))
            .field("framerate", gst::Fraction::new(int(num, 30), int(den, 1)))
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build(),
    );
    chain.push(caps);
    Ok(chain)
}

/// Põe a propriedade de enumeração `name` no valor de apelido `nick` (ex.:
/// `mode` = `2160p2997`). Erro se o GStreamer instalado não conhece o valor
/// (sem isso a placa ficaria no padrão, NTSC).
fn set_enum_nick(element: &gst::Element, name: &str, nick: &str) -> OutputResult<()> {
    let pspec = element.find_property(name).ok_or_else(|| {
        OutputError::InvalidTarget(format!("{} sem a opção \"{name}\"", element.name()))
    })?;
    let value = gst::glib::EnumClass::with_type(pspec.value_type())
        .and_then(|class| class.to_value_by_nick(nick))
        .ok_or_else(|| {
            OutputError::InvalidTarget(format!(
                "este GStreamer não tem o formato \"{nick}\" para a placa"
            ))
        })?;
    element.set_property_from_value(name, &value);
    Ok(())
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
            .max_buffers(MAX_QUEUED)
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
                // A mesma colorimetria do NV12 da placa: o processador e a
                // placa dão a mesma cor (e o 4K não vira BT.2020 por engano).
                .field(
                    "colorimetry",
                    YuvMatrix::for_height(format.height).colorimetry(),
                )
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

        let shared = Arc::new(Shared::new(&config.target));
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
            format,
            max_buffers: MAX_QUEUED,
            yuv: Some(YuvFormat::new(
                YuvLayout::Nv12,
                YuvMatrix::for_height(format.height),
            )),
            rgba_caps: video_caps,
            sent: Mutex::new(Sent::Rgba),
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

        // O que a saída pede à placa: UYVY (ou v210 no SDI de 10 bits), na
        // cor que vai sair (a mesma que o `videoconvert` usaria).
        let yuv = match &config.target {
            OutputTarget::Ndi {
                name,
                width,
                height,
                fps_num,
                fps_den,
            } => {
                if name.trim().is_empty() {
                    return Err(OutputError::InvalidTarget(
                        "dê um nome para a saída NDI".into(),
                    ));
                }
                let chain =
                    ndi_video_chain(&format, (*width, *height), (*fps_num, *fps_den), &vconvert)?;
                let combiner = make("ndisinkcombiner")?;
                let sink = make("ndisink")?;
                sink.set_property("ndi-name", name.trim());
                let mut video: Vec<&gst::Element> = vec![&video_src_el, &vqueue, &vconvert];
                video.extend(chain.iter());
                let audio = [&audio_src_el, &aqueue, &aconvert, &aresample];
                pipeline.add_many(video.iter().copied())?;
                pipeline.add_many(audio)?;
                pipeline.add_many([&combiner, &sink])?;
                gst::Element::link_many(video.iter().copied())?;
                gst::Element::link_many(audio)?;
                let last = chain
                    .last()
                    .ok_or_else(|| OutputError::Gst("vídeo do NDI vazio".into()))?;
                last.link_pads(Some("src"), &combiner, Some("video"))?;
                link_request(&aresample, &combiner, "audio")?;
                combiner.link(&sink)?;
                ndi_yuv(&format)
            }
            OutputTarget::DeckLink {
                device,
                persistent_id,
                mode,
                ten_bit,
            } => {
                let m = sintonia_core::sdi::sdi_mode(mode).ok_or_else(|| {
                    OutputError::InvalidTarget(format!("formato SDI desconhecido: {mode}"))
                })?;
                let chain = sdi_video_chain(m, *ten_bit, &vconvert)?;
                let vsink = make("decklinkvideosink")?;
                set_enum_nick(&vsink, "mode", m.id)?;
                set_enum_nick(
                    &vsink,
                    "video-format",
                    if *ten_bit { "10bit-yuv" } else { "8bit-yuv" },
                )?;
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
                // Vídeo e áudio no mesmo conector (Duo/Quad: pelo `persistent-id`).
                for sink in [&vsink, &asink] {
                    match persistent_id {
                        Some(id) if sink.has_property("persistent-id") => {
                            sink.set_property("persistent-id", *id);
                        }
                        _ => {
                            sink.set_property("device-number", i32::try_from(*device).unwrap_or(0))
                        }
                    }
                }
                let mut video: Vec<&gst::Element> = vec![&video_src_el, &vqueue, &vconvert];
                video.extend(chain.iter());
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
                sdi_yuv(m, *ten_bit)
            }
            _ => {
                return Err(OutputError::InvalidTarget(
                    "alvo não é uma saída sem compressão".into(),
                ));
            }
        };

        let shared = Arc::new(Shared::new(&config.target));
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
        let rgba_caps = video_src.caps().unwrap_or_else(gst::Caps::new_empty);
        let feeder = Arc::new(OutputFeeder {
            video: video_src,
            audio: audio_src,
            base_pts: Mutex::new(None),
            accepting: AtomicBool::new(true),
            dropped: AtomicU64::new(0),
            frame_bytes,
            max_bytes: frame_bytes * 4,
            format,
            max_buffers: RAW_QUEUED,
            yuv: Some(yuv),
            rgba_caps,
            sent: Mutex::new(Sent::Rgba),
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
        .max_buffers(RAW_QUEUED)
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
                let text = shared.clean(&err.error().to_string());
                let detalhe = err.debug().map(|d| shared.clean(d.as_str()));
                tracing::error!(?detalhe, "erro na saída: {text}");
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Passa quadros RGBA do projeto pela cadeia da SDI e devolve as caps que
    /// chegariam na placa.
    fn chain_caps(mode: &str, ten_bit: bool) -> gst::Caps {
        let m = sintonia_core::sdi::sdi_mode(mode).expect("modo");
        negotiate(&VideoFormat::new(640, 360, 30, 1), mode, |convert| {
            sdi_video_chain(m, ten_bit, convert).expect("cadeia")
        })
    }

    /// Quadros RGBA do `project` → conversão → `make_chain` → caps negociadas.
    fn negotiate(
        project: &VideoFormat,
        mode: &str,
        make_chain: impl FnOnce(&gst::Element) -> Vec<gst::Element>,
    ) -> gst::Caps {
        negotiate_from(project, None, mode, make_chain).0
    }

    /// Quadros do `project` em RGBA (`yuv` = `None`) ou no YUV que a placa
    /// entrega → conversão → `make_chain`. Devolve as caps negociadas e se o
    /// `videoconvert` só passou os quadros adiante (sem converter).
    fn negotiate_from(
        project: &VideoFormat,
        yuv: Option<YuvFormat>,
        mode: &str,
        make_chain: impl FnOnce(&gst::Element) -> Vec<gst::Element>,
    ) -> (gst::Caps, bool) {
        gst::init().expect("gst");
        let pipeline = gst::Pipeline::new();
        let src = make("videotestsrc").expect("src");
        src.set_property("num-buffers", 6i32);
        let src_caps = make("capsfilter").expect("caps");
        let caps = match yuv {
            Some(yuv) => yuv_caps(project, yuv),
            None => gst::Caps::builder("video/x-raw")
                .field("format", "RGBA")
                .field("width", project.width as i32)
                .field("height", project.height as i32)
                .field(
                    "framerate",
                    gst::Fraction::new(project.fps_num as i32, project.fps_den as i32),
                )
                .build(),
        };
        src_caps.set_property("caps", caps);
        let convert = make("videoconvert").expect("convert");
        // Os buffers que entram e saem da conversão: os mesmos = não converteu.
        let seen: [Arc<Mutex<Vec<usize>>>; 2] = Default::default();
        for (pad, list) in ["sink", "src"].into_iter().zip(seen.iter()) {
            let list = Arc::clone(list);
            convert.static_pad(pad).expect("pad").add_probe(
                gst::PadProbeType::BUFFER,
                move |_, info| {
                    if let Some(b) = info.buffer() {
                        list.lock().push(b.as_ptr() as usize);
                    }
                    gst::PadProbeReturn::Ok
                },
            );
        }
        let chain = make_chain(&convert);
        let sink = make("fakesink").expect("sink");
        let mut all = vec![&src, &src_caps, &convert];
        all.extend(chain.iter());
        all.push(&sink);
        pipeline.add_many(all.iter().copied()).expect("add");
        gst::Element::link_many(all.iter().copied()).expect("link");
        pipeline.set_state(gst::State::Playing).expect("play");
        let bus = pipeline.bus().expect("bus");
        let msg = bus
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(20),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .expect("terminou");
        if let gst::MessageView::Error(e) = msg.view() {
            panic!("{mode}: {}", e.error());
        }
        let caps = sink
            .static_pad("sink")
            .and_then(|p| p.current_caps())
            .expect("caps negociadas");
        let _ = pipeline.set_state(gst::State::Null);
        let (inn, out) = (seen[0].lock().clone(), seen[1].lock().clone());
        (caps, !inn.is_empty() && inn == out)
    }

    #[test]
    fn yuv_from_the_gpu_goes_through_without_converting() {
        // NDI no tamanho do projeto e menor (a escala vem depois da conversão).
        let project = VideoFormat::new(640, 360, 30, 1);
        for (size, rate) in [((0, 0), (0, 0)), ((320, 180), (15, 1))] {
            let (caps, passed) = negotiate_from(&project, Some(ndi_yuv(&project)), "ndi", |c| {
                ndi_video_chain(&project, size, rate, c).expect("cadeia")
            });
            assert!(passed, "NDI {size:?}: o videoconvert converteu ({caps})");
            let s = caps.structure(0).expect("estrutura");
            assert_eq!(s.get::<&str>("format").ok(), Some("UYVY"));
        }
        // SDI: HD, entrelaçado, SD (outra cor e escala) e 4K em 10 bits.
        for (mode, ten_bit, project, format, colorimetry) in [
            (
                "1080p2997",
                false,
                (1920, 1080, 30000, 1001),
                "UYVY",
                "bt709",
            ),
            (
                "1080i5994",
                false,
                (1920, 1080, 30000, 1001),
                "UYVY",
                "bt709",
            ),
            ("ntsc", false, (640, 360, 30000, 1001), "UYVY", "bt601"),
            ("720p50", true, (1280, 720, 50, 1), "v210", "bt709"),
            (
                "2160p2997",
                true,
                (3840, 2160, 30000, 1001),
                "v210",
                "bt2020",
            ),
        ] {
            let m = sintonia_core::sdi::sdi_mode(mode).expect("modo");
            let (w, h, num, den) = project;
            let project = VideoFormat::new(w, h, num, den);
            let yuv = sdi_yuv(m, ten_bit);
            let (caps, passed) = negotiate_from(&project, Some(yuv), mode, |c| {
                sdi_video_chain(m, ten_bit, c).expect("cadeia")
            });
            assert!(passed, "{mode}: o videoconvert converteu ({caps})");
            let s = caps.structure(0).expect("estrutura");
            assert_eq!(s.get::<&str>("format").ok(), Some(format), "{mode}");
            assert_eq!(
                s.get::<&str>("colorimetry").ok(),
                Some(colorimetry),
                "{mode}: {caps}"
            );
        }
        // RGBA (mixer no processador): aí sim converte.
        let project = VideoFormat::new(640, 360, 30, 1);
        let (_, passed) = negotiate_from(&project, None, "ndi rgba", |c| {
            ndi_video_chain(&project, (0, 0), (0, 0), c).expect("cadeia")
        });
        assert!(!passed);
    }

    #[test]
    fn every_kind_of_sdi_mode_negotiates() {
        for (mode, ten_bit, format, w, h, interlaced) in [
            ("1080p2997", false, "UYVY", 1920, 1080, false),
            ("1080i5994", false, "UYVY", 1920, 1080, true),
            ("720p50", true, "v210", 1280, 720, false),
            ("ntsc", false, "UYVY", 720, 486, true),
            ("pal-widescreen", false, "UYVY", 720, 576, true),
            ("2160p2997", true, "v210", 3840, 2160, false),
            ("4kdcip24", false, "UYVY", 4096, 2160, false),
        ] {
            let caps = chain_caps(mode, ten_bit);
            let s = caps.structure(0).expect("estrutura");
            assert_eq!(s.get::<&str>("format").ok(), Some(format), "{mode}: {caps}");
            assert_eq!(s.get::<i32>("width").ok(), Some(w), "{mode}");
            assert_eq!(s.get::<i32>("height").ok(), Some(h), "{mode}");
            let m = sintonia_core::sdi::sdi_mode(mode).expect("modo");
            let fps = s.get::<gst::Fraction>("framerate").expect("fps");
            assert_eq!(
                (fps.numer(), fps.denom()),
                (m.fps_num as i32, m.fps_den as i32),
                "{mode}: {caps}"
            );
            let mode_field = s.get::<&str>("interlace-mode").unwrap_or("progressive");
            assert_eq!(mode_field != "progressive", interlaced, "{mode}: {caps}");
        }
    }

    #[test]
    fn ndi_quality_scales_and_changes_the_rate() {
        let project = VideoFormat::new(1280, 720, 30, 1);
        // Menor e mais lento (retorno de palco, monitor na rede).
        let caps = negotiate(&project, "ndi 640x360 15", |convert| {
            ndi_video_chain(&project, (640, 360), (15, 1), convert).expect("cadeia")
        });
        let s = caps.structure(0).expect("estrutura");
        assert_eq!(s.get::<&str>("format").ok(), Some("UYVY"), "{caps}");
        assert_eq!(s.get::<i32>("width").ok(), Some(640));
        assert_eq!(s.get::<i32>("height").ok(), Some(360));
        let fps = s.get::<gst::Fraction>("framerate").expect("fps");
        assert_eq!((fps.numer(), fps.denom()), (15, 1));
        // Igual ao projeto: só a conversão de cor.
        let convert = make("videoconvert").expect("convert");
        let same = ndi_video_chain(&project, (1280, 720), (30, 1), &convert).expect("cadeia");
        assert_eq!(same.len(), 1);
        let caps = negotiate(&project, "ndi igual", |convert| {
            ndi_video_chain(&project, (0, 0), (0, 0), convert).expect("cadeia")
        });
        let s = caps.structure(0).expect("estrutura");
        assert_eq!(s.get::<i32>("width").ok(), Some(1280), "{caps}");
    }
}
