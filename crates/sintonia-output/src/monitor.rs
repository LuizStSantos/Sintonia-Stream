//! Monitor de áudio: toca o master nos fones/caixas do computador
//! (equivalente ao "Headphones" de switchers como o vMix).
//!
//! ```text
//! mixer ──ProgramTick.audio──▶ MonitorFeeder ─▶ appsrc ─ audioconvert ─ audioresample ─ sink do SO
//! ```
//! O sink roda com `sync=false`: o mixer já entrega o áudio no ritmo exato do
//! vídeo, e o buffer do dispositivo absorve o jitter.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::AUDIO_FORMAT;
use sintonia_core::audio::AtomicF32;
use sintonia_core::capture::device_monitor_lock;
use sintonia_mixer::{ProgramSink, ProgramTick};

use crate::encoder::set_prop;
use crate::error::{OutputError, OutputResult};

/// Sinks de áudio em ordem de preferência por sistema (o primeiro instalado vence).
const SINKS: &[&str] = &[
    "wasapi2sink",
    "wasapisink",
    "directsoundsink",
    "osxaudiosink",
    "pulsesink",
    "pipewiresink",
    "alsasink",
    "autoaudiosink",
];

/// Saídas de áudio achadas na última busca (`None`: ainda não buscou).
static OUTPUTS: Mutex<Option<Vec<gst::Device>>> = Mutex::new(None);

/// Procura as saídas de áudio agora e guarda a lista. Pode levar segundos
/// (liga um monitor de dispositivos): nunca na thread da interface.
pub fn probe_audio_outputs() -> Vec<String> {
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Audio/Sink"), None);
    let found: Vec<gst::Device> = {
        // Provedores do GStreamer são únicos no processo: um monitor por vez.
        let _lock = device_monitor_lock();
        if monitor.start().is_err() {
            Vec::new()
        } else {
            let list = monitor.devices().into_iter().collect();
            monitor.stop();
            list
        }
    };
    *OUTPUTS.lock() = Some(found);
    audio_output_devices()
}

/// Nomes das saídas de áudio da última busca, em ordem e sem repetição. Não
/// espera: vazio enquanto [`probe_audio_outputs`] não rodou.
pub fn audio_output_devices() -> Vec<String> {
    let mut names: Vec<String> = OUTPUTS
        .lock()
        .iter()
        .flatten()
        .map(|d| d.display_name().to_string())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Saída de áudio pelo nome, da última busca (busca agora só se nunca buscou:
/// ao abrir o programa com uma saída escolhida).
fn find_output(name: &str) -> Option<gst::Device> {
    if OUTPUTS.lock().is_none() {
        probe_audio_outputs();
    }
    OUTPUTS
        .lock()
        .iter()
        .flatten()
        .find(|d| d.display_name() == name)
        .cloned()
}

/// Cria o elemento de saída: o dispositivo pedido, ou o padrão do sistema.
fn make_sink(device: Option<&str>) -> OutputResult<gst::Element> {
    if let Some(name) = device {
        if let Some(dev) = find_output(name)
            && let Ok(el) = dev.create_element(None)
        {
            return Ok(el);
        }
        tracing::warn!(
            device = name,
            "dispositivo de áudio não encontrado; usando o padrão"
        );
    }
    SINKS
        .iter()
        .find_map(|f| gst::ElementFactory::make(f).build().ok())
        .ok_or_else(|| OutputError::MissingElement("saída de áudio (wasapi/pulse/osxaudio)".into()))
}

/// Recebe o áudio do master e o entrega ao monitor.
pub struct MonitorFeeder {
    src: gst_app::AppSrc,
    volume: AtomicF32,
    accepting: AtomicBool,
}

impl std::fmt::Debug for MonitorFeeder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MonitorFeeder")
            .field("volume", &self.volume.get())
            .finish_non_exhaustive()
    }
}

impl ProgramSink for MonitorFeeder {
    fn push(&self, tick: &ProgramTick) {
        if !self.accepting.load(Ordering::Acquire) {
            return;
        }
        let volume = self.volume.get();
        let bytes: Vec<u8> = tick
            .audio
            .iter()
            .flat_map(|s| (s * volume).clamp(-1.0, 1.0).to_le_bytes())
            .collect();
        let _ = self.src.push_buffer(gst::Buffer::from_mut_slice(bytes));
    }
}

#[derive(Debug, Default)]
struct Shared {
    error: Mutex<Option<String>>,
    stop: AtomicBool,
}

/// Saída de áudio do master para o computador.
pub struct AudioMonitor {
    pipeline: gst::Pipeline,
    feeder: Arc<MonitorFeeder>,
    shared: Arc<Shared>,
    bus_thread: Option<JoinHandle<()>>,
    device_label: String,
}

impl std::fmt::Debug for AudioMonitor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioMonitor")
            .field("device", &self.device_label)
            .finish_non_exhaustive()
    }
}

impl AudioMonitor {
    /// Abre a saída de áudio (`device = None` = padrão do sistema).
    pub fn start(device: Option<&str>, volume: f32) -> OutputResult<Self> {
        let caps = gst::Caps::builder("audio/x-raw")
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
        // ~300 ms de folga; se o dispositivo travar, descarta em vez de acumular atraso.
        let max_bytes = u64::from(AUDIO_FORMAT.sample_rate) * 8 * 3 / 10;
        let src = gst_app::AppSrc::builder()
            .name("monitor_src")
            .caps(&caps)
            .format(gst::Format::Time)
            .is_live(true)
            .do_timestamp(true)
            .block(false)
            .max_bytes(max_bytes)
            .leaky_type(gst_app::AppLeakyType::Downstream)
            .build();
        let convert = gst::ElementFactory::make("audioconvert")
            .build()
            .map_err(|_| OutputError::MissingElement("audioconvert".into()))?;
        let resample = gst::ElementFactory::make("audioresample")
            .build()
            .map_err(|_| OutputError::MissingElement("audioresample".into()))?;
        let sink = make_sink(device)?;
        set_prop(&sink, "sync", "false");
        set_prop(&sink, "buffer-time", "120000");
        set_prop(&sink, "latency-time", "10000");

        let pipeline = gst::Pipeline::with_name("sintonia-monitor");
        let src_el = src.clone().upcast::<gst::Element>();
        let chain = [&src_el, &convert, &resample, &sink];
        pipeline.add_many(chain)?;
        gst::Element::link_many(chain)?;

        let shared = Arc::new(Shared::default());
        let bus = pipeline
            .bus()
            .ok_or_else(|| OutputError::Gst("pipeline sem bus".into()))?;
        let bus_thread = {
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("monitor-bus".into())
                .spawn(move || {
                    while !shared.stop.load(Ordering::Acquire) {
                        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(100)) else {
                            continue;
                        };
                        if let gst::MessageView::Error(err) = msg.view() {
                            let text = err.error().to_string();
                            tracing::warn!(debug = ?err.debug(), "monitor de áudio: {text}");
                            *shared.error.lock() = Some(text);
                        }
                    }
                })
                .map_err(|e| OutputError::Gst(format!("thread do bus: {e}")))?
        };

        let feeder = Arc::new(MonitorFeeder {
            src,
            volume: AtomicF32::new(volume),
            accepting: AtomicBool::new(true),
        });
        let device_label = device.unwrap_or("Padrão do sistema").to_owned();
        let mut this = Self {
            pipeline,
            feeder,
            shared,
            bus_thread: Some(bus_thread),
            device_label,
        };
        if let Err(e) = this.pipeline.set_state(gst::State::Playing) {
            this.shutdown();
            return Err(OutputError::Gst(format!(
                "não foi possível abrir a saída de áudio: {e}"
            )));
        }
        tracing::info!(device = %this.device_label, "monitor de áudio ligado");
        Ok(this)
    }

    /// Objeto a registrar no mixer.
    pub fn feeder(&self) -> Arc<MonitorFeeder> {
        Arc::clone(&self.feeder)
    }

    pub fn set_volume(&self, volume: f32) {
        self.feeder.volume.set(volume.clamp(0.0, 2.0));
    }

    pub fn device_label(&self) -> &str {
        &self.device_label
    }

    /// Último erro do dispositivo (ex.: fones desconectados).
    pub fn error(&self) -> Option<String> {
        self.shared.error.lock().clone()
    }

    fn shutdown(&mut self) {
        self.feeder.accepting.store(false, Ordering::Release);
        let _ = self.pipeline.set_state(gst::State::Null);
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.bus_thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for AudioMonitor {
    fn drop(&mut self) {
        self.shutdown();
        tracing::info!("monitor de áudio desligado");
    }
}
