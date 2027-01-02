//! Implementação da engine.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::{Mutex, RwLock};
use sintonia_core::automation::RecordingOrigin;
use sintonia_core::camera::{CameraMode, CameraSetting};
use sintonia_core::capture::{
    AudioChoice, CaptureDevice, CaptureRequest, DeviceCategory, VideoChoice,
};
use sintonia_core::look::InputLook;
use sintonia_core::ndi::NdiQuality;
use sintonia_core::overlay::{
    DataSourceStatus, FieldBinding, LayerKind, OVERLAY_CHANNELS, OverlayModel, OverlaySettings,
};
use sintonia_core::preset::{PresetAudio, PresetSource, PresetVideo};
use sintonia_core::sdi::ExternalSource;
use sintonia_core::settings::{LOW_DISK_BYTES, STREAM_DESTINATIONS, Settings, StreamProtocol};
use sintonia_core::state::{InputInfo, InputKind, MixerStatus, OutputInfo, OutputState};
use sintonia_core::transition::ClickAction;
use sintonia_core::{InputId, TransitionConfig, VideoFormat, VideoFrame};
use sintonia_media::{
    CaptureInput, DeviceHandle, DeviceWatcher, FileInput, LiveAudio, LiveSpec, LiveVideo,
};
use sintonia_mixer::{Mixer, MixerEvent, SinkId};
use sintonia_output::{AudioMonitor, OutputConfig, OutputPipeline, OutputTarget};

use crate::error::{EngineError, EngineResult};
use crate::overlays::{Overlays, Pending, TitleEntry, TitleFields};
use crate::playlist::{
    Playlist, PlaylistItem, PlaylistOptions, PlaylistState, PlaylistStatus, item_time,
};
use crate::source::Source;

mod automation;
mod gpu;
mod preset;
mod vertical;

pub use automation::{AutomationLogEntry, AutomationStatus, ScreenRequest};
pub use gpu::GpuStatus;
pub use preset::{PresetEvent, PresetProgress};

/// Tempo máximo para finalizar uma saída (gravar o índice do MP4, fechar o RTMP...).
const OUTPUT_STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// Intervalo das verificações de rotina (reconexão, espaço em disco).
const SUPERVISE_EVERY: Duration = Duration::from_millis(500);
/// Intervalo da checagem de espaço em disco durante a gravação.
const DISK_CHECK_EVERY: Duration = Duration::from_secs(10);
/// Duração máxima do efeito próprio do clique da entrada.
const MAX_CLICK_MS: u32 = 10_000;

/// Nome de cada destino de transmissão, na ordem ("YouTube da igreja", "Destino 2"…).
fn destination_names(s: &Settings) -> Vec<String> {
    s.stream
        .destinations
        .iter()
        .enumerate()
        .map(|(i, d)| d.label(i))
        .collect()
}

/// Espera antes da tentativa `attempt` de reconexão: 2, 4, 8, 16, 30, 30... s.
fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_secs((1u64 << attempt.min(5)).min(30))
}

/// Informações de diagnóstico exibidas na interface.
/// Câmera aberta: o que ela oferece, o que foi escolhido e o modo em uso.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraFormatInfo {
    /// Modos anunciados pela câmera (vazio = ela não informa).
    pub modes: Vec<CameraMode>,
    /// A escolha (cada parte pode estar no automático).
    pub setting: CameraSetting,
    /// O modo pedido à câmera (`None` = como o sistema abriu).
    pub mode: Option<CameraMode>,
}

#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    pub gstreamer_version: String,
    /// Elementos GStreamer obrigatórios que não foram encontrados.
    pub missing_elements: Vec<String>,
    pub video_encoders: Vec<String>,
    pub audio_encoders: Vec<String>,
    /// Encoders de vídeo instalados: (nome amigável, fábrica GStreamer, hardware?).
    pub video_encoder_choices: Vec<(String, String, bool)>,
    /// Tipos de captura suportados neste computador: (rótulo, disponível?).
    pub capture_support: Vec<(String, bool)>,
}

/// Estado do monitor de áudio (fones/caixas do PC).
#[derive(Debug, Clone, Default)]
pub struct MonitorInfo {
    pub enabled: bool,
    pub device: String,
    pub volume: f32,
    /// Problema ao abrir/usar o dispositivo.
    pub error: Option<String>,
}

/// Tudo que a interface precisa para desenhar um quadro.
#[derive(Debug, Clone)]
pub struct EngineSnapshot {
    pub inputs: Vec<InputInfo>,
    pub mixer: MixerStatus,
    pub streams: Vec<OutputInfo>,
    pub recording: OutputInfo,
    pub monitor: MonitorInfo,
    /// Espaço livre (bytes) quando está abaixo do limite durante a gravação.
    pub disk_low: Option<u64>,
    /// Uso de CPU do computador inteiro (0–100 %), medido a cada segundo.
    pub cpu_percent: Option<f32>,
    /// MultiCorder: uma gravação por entrada (nome da entrada, estado).
    pub multicorder: Vec<(String, OutputInfo)>,
    /// Item da PlayList no ar (`None` = parada).
    pub playlist_current: Option<usize>,
    /// Saída Externa: NDI e/ou SDI (nome, estado).
    pub external: Vec<(String, OutputInfo)>,
    /// Saída vertical 9:16 (`None` = desligada).
    pub vertical: Option<VerticalStatus>,
}

/// Saída vertical ligada, para a interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerticalStatus {
    /// Mostrar o monitor ao lado do Output.
    pub monitor: bool,
    /// "Fundo desfocado · 1080×1920".
    pub summary: String,
    /// Destinos 9:16 no ar (ou conectando).
    pub streaming: usize,
    /// Gravando o arquivo vertical.
    pub recording: bool,
}

/// Pedido de entrada ao vivo já validado, pronto para abrir.
struct PreparedCapture {
    spec: LiveSpec,
    has_video: bool,
    audio_from: Option<InputId>,
    /// Como abrir de novo (preset).
    recipe: PresetSource,
}

struct InputEntry {
    input: Source,
    auto_play: bool,
    auto_pause: bool,
    /// Usa o áudio desta outra entrada (ex.: câmera + microfone).
    audio_from: Option<InputId>,
    /// Título: leva ao ar o som das entradas das camadas Entrada do modelo.
    layers_audio: bool,
    /// De onde a entrada veio, para salvar no preset.
    origin: PresetSource,
    /// Caixa recolhida na lista.
    collapsed: bool,
    /// Categoria (cor), como no vMix.
    category: Option<u8>,
    /// O que o clique na caixa da entrada faz.
    click: ClickAction,
}

struct ActiveOutput {
    pipeline: OutputPipeline,
    sink: SinkRef,
}

/// Onde a saída recebe os quadros: direto do mixer ou da saída vertical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SinkRef {
    Mixer(SinkId),
    Vertical(u64),
}

/// Reconexão agendada de um destino que caiu.
struct Retry {
    at: Instant,
    attempt: u32,
    last_error: String,
}

#[derive(Default)]
struct StreamSlot {
    active: Option<ActiveOutput>,
    retry: Option<Retry>,
}

struct MonitorSlot {
    monitor: AudioMonitor,
    sink: SinkId,
}

/// Medição de CPU (o `sysinfo` precisa de duas leituras espaçadas).
struct CpuSampler {
    /// `None` se o sistema não deixou medir: a barra de status só não mostra a CPU.
    system: Option<sysinfo::System>,
    measured: Option<Instant>,
    value: Option<f32>,
}

impl CpuSampler {
    fn new() -> Self {
        let system = sysinfo::System::new()
            .inspect_err(|e| tracing::warn!("uso de CPU indisponível: {e}"))
            .ok();
        Self {
            system,
            measured: None,
            value: None,
        }
    }

    fn sample(&mut self, now: Instant) {
        let Some(system) = self.system.as_mut() else {
            return;
        };
        if self
            .measured
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return;
        }
        system.refresh_cpu_usage();
        // A primeira leitura só arma a medição.
        if self.measured.is_some() {
            self.value = Some(system.global_cpu_usage().clamp(0.0, 100.0));
        }
        self.measured = Some(now);
    }
}

#[derive(Default)]
struct DiskState {
    checked: Option<Instant>,
    low: Option<u64>,
}

struct Inner {
    format: VideoFormat,
    settings: RwLock<Settings>,
    settings_path: Option<PathBuf>,
    mixer: Mixer,
    inputs: RwLock<Vec<InputEntry>>,
    streams: Mutex<Vec<StreamSlot>>,
    recording: Mutex<Option<ActiveOutput>>,
    monitor: Mutex<Option<MonitorSlot>>,
    monitor_error: Mutex<Option<String>>,
    disk: Mutex<DiskState>,
    cpu: Mutex<CpuSampler>,
    /// Saídas sendo finalizadas em segundo plano.
    finishing: Mutex<Vec<JoinHandle<()>>>,
    diagnostics: Diagnostics,
    /// Monitor de dispositivos de captura (ligado em segundo plano no início).
    devices: Mutex<Option<DeviceWatcher>>,
    /// Última lista de dispositivos, pela chave, para abrir as entradas.
    device_handles: Mutex<HashMap<String, (CaptureDevice, DeviceHandle)>>,
    /// Entradas ao vivo abrindo em segundo plano e as que já abriram.
    capture_pending: std::sync::atomic::AtomicUsize,
    capture_opened: Mutex<Vec<(PreparedCapture, sintonia_media::MediaResult<CaptureInput>)>>,
    /// Último pedido para a Tela cheia (a interface recolhe a cada quadro).
    screen_request: Mutex<Option<ScreenRequest>>,
    overlays: Overlays,
    /// MultiCorder: gravações por entrada em andamento.
    multicorder: Mutex<Vec<IsoRecording>>,
    playlist: Mutex<PlaylistState>,
    /// Saída Externa em andamento (NDI e/ou SDI).
    external: Mutex<Vec<ExternalOut>>,
    /// Saídas da Externa que não ligaram enquanto as outras estão no ar
    /// (nome, motivo): aparecem no botão até desligar a Externa.
    external_failed: Mutex<Vec<(String, String)>>,
    /// Preset abrindo/salvando em segundo plano.
    preset: Mutex<preset::PresetState>,
    /// Automação: relógio, estado vigiado e registro.
    automation: Mutex<automation::AutomationState>,
    /// Saída vertical 9:16 ligada.
    vertical: Mutex<Option<vertical::VerticalBus>>,
    /// Gravação vertical ("… vertical.mp4") junto com a gravação.
    recording_vertical: Mutex<Option<ActiveOutput>>,
    /// Gravações sendo finalizadas e as que já ficaram prontas no disco.
    finished: Arc<Mutex<automation::FinishedRecordings>>,
    /// Placa de vídeo: lista e último teste (feitos em segundo plano).
    gpu: gpu::GpuState,
    /// A placa da janela e o Preview/Output nela (fase 2 do ADR 0006).
    screen: Mutex<gpu::ScreenLink>,
    stop: AtomicBool,
}

/// Qual saída externa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExternalKind {
    /// Índice em `ExternalSettings::ndi`.
    Ndi(usize),
    /// Índice em `ExternalSettings::sdi`.
    Sdi(usize),
}

struct ExternalOut {
    kind: ExternalKind,
    label: String,
    active: ActiveOutput,
}

/// Uma gravação do MultiCorder (uma entrada ou o Output).
struct IsoRecording {
    title: String,
    /// `None` = o Output.
    input: Option<InputId>,
    active: ActiveOutput,
}

/// A engine do Sintonia Stream.
pub struct Engine {
    inner: Arc<Inner>,
    event_thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("format", &self.inner.format)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Inicializa o GStreamer, o mixer, o monitor de áudio e a automação.
    ///
    /// `settings_path`: onde salvar alterações de configuração (`None` = não persiste).
    pub fn new(mut settings: Settings, settings_path: Option<PathBuf>) -> EngineResult<Self> {
        // Regras antigas com "Destino N" passam a usar o nome que o destino tem hoje.
        let names = destination_names(&settings);
        settings.automation.sync_destination_names(&names, &names);
        settings.normalize();
        sintonia_media::init()?;
        let format = settings.video;
        let mixer = Mixer::start(format)?;
        mixer.set_loudness(settings.audio.loudness_config());

        let mut required: Vec<&str> = sintonia_media::REQUIRED_ELEMENTS.to_vec();
        // splitmuxsink: gravação dividida em partes.
        required.extend([
            "appsrc",
            "h264parse",
            "aacparse",
            "flvmux",
            "mp4mux",
            "splitmuxsink",
        ]);
        let video_encoders = sintonia_output::available_video_encoders();
        let diagnostics = Diagnostics {
            gstreamer_version: sintonia_media::gstreamer_version(),
            missing_elements: sintonia_media::missing_elements(&required),
            video_encoders: video_encoders
                .iter()
                .map(|e| format!("{} ({})", e.label, e.factory))
                .collect(),
            audio_encoders: sintonia_output::available_audio_encoders()
                .iter()
                .map(|e| format!("{} ({})", e.label, e.factory))
                .collect(),
            video_encoder_choices: video_encoders
                .iter()
                .map(|e| (e.label.to_owned(), e.factory.to_owned(), e.hardware))
                .collect(),
            capture_support: sintonia_media::capture_support()
                .into_iter()
                .map(|(label, ok)| (label.to_owned(), ok))
                .collect(),
        };
        if !diagnostics.missing_elements.is_empty() {
            tracing::warn!(missing = ?diagnostics.missing_elements, "elementos GStreamer ausentes");
        }

        let events = mixer.events();
        for (i, c) in settings.overlays.channels.iter().enumerate() {
            mixer.set_overlay_effect(i, c.transition());
        }
        let overlays = Overlays::new(format);
        overlays.data.set_sources(settings.overlays.sources.clone());
        let inner = Arc::new(Inner {
            format,
            settings: RwLock::new(settings),
            settings_path,
            mixer,
            inputs: RwLock::new(Vec::new()),
            streams: Mutex::new(
                (0..STREAM_DESTINATIONS)
                    .map(|_| StreamSlot::default())
                    .collect(),
            ),
            recording: Mutex::new(None),
            monitor: Mutex::new(None),
            monitor_error: Mutex::new(None),
            disk: Mutex::new(DiskState::default()),
            cpu: Mutex::new(CpuSampler::new()),
            finishing: Mutex::new(Vec::new()),
            finished: Arc::default(),
            gpu: Arc::default(),
            screen: Mutex::default(),
            diagnostics,
            devices: Mutex::new(None),
            device_handles: Mutex::new(HashMap::new()),
            capture_pending: std::sync::atomic::AtomicUsize::new(0),
            capture_opened: Mutex::new(Vec::new()),
            screen_request: Mutex::new(None),
            overlays,
            multicorder: Mutex::new(Vec::new()),
            playlist: Mutex::new(PlaylistState::default()),
            external: Mutex::new(Vec::new()),
            external_failed: Mutex::new(Vec::new()),
            preset: Mutex::new(preset::PresetState::default()),
            automation: Mutex::new(automation::AutomationState::default()),
            vertical: Mutex::new(None),
            recording_vertical: Mutex::new(None),
            stop: AtomicBool::new(false),
        });
        inner.restart_monitor();
        // Mixer na placa de vídeo escolhida (em segundo plano).
        let gpu = inner.settings.read().gpu.clone();
        inner.apply_gpu_mixer(gpu);
        let vertical = inner.settings.read().vertical.clone();
        if let Err(e) = inner.apply_vertical(&vertical) {
            tracing::warn!("saída vertical: {e}");
        }

        // Procurar dispositivos pode levar alguns segundos (drivers, NDI na rede):
        // nunca na thread da interface nem atrasando a abertura da janela.
        {
            let weak = Arc::downgrade(&inner);
            let spawned = thread::Builder::new()
                .name("sintonia-dispositivos".into())
                .spawn(move || {
                    let watcher = DeviceWatcher::start();
                    if let Some(inner) = weak.upgrade()
                        && !inner.stop.load(Ordering::Acquire)
                    {
                        *inner.devices.lock() = Some(watcher);
                    }
                    // As listas das Configurações (saída de áudio no PC) e da
                    // Externa (saídas das placas Blackmagic) já prontas.
                    sintonia_output::probe_audio_outputs();
                    sintonia_output::probe_decklink_outputs();
                });
            if let Err(e) = spawned {
                tracing::warn!("não foi possível procurar dispositivos: {e}");
            }
        }

        let weak = Arc::downgrade(&inner);
        let event_thread = thread::Builder::new()
            .name("sintonia-automation".into())
            .spawn(move || {
                let mut last_supervise = Instant::now();
                loop {
                    let Some(inner) = weak.upgrade() else { break };
                    if inner.stop.load(Ordering::Acquire) {
                        break;
                    }
                    if last_supervise.elapsed() >= SUPERVISE_EVERY {
                        inner.supervise();
                        last_supervise = Instant::now();
                    }
                    inner.playlist_tick();
                    Engine::from_inner(inner).automation_tick();
                    match events.recv_timeout(Duration::from_millis(100)) {
                        Ok(event) => {
                            if let Some(inner) = weak.upgrade() {
                                inner.handle_event(&event);
                                Engine::from_inner(inner).automation_event(&event);
                            }
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .map_err(|e| EngineError::Multiple(format!("thread de automação: {e}")))?;

        Ok(Self {
            inner,
            event_thread: Some(event_thread),
        })
    }

    // ------------------------------------------------------------ geral

    pub fn format(&self) -> VideoFormat {
        self.inner.format
    }

    pub fn diagnostics(&self) -> &Diagnostics {
        &self.inner.diagnostics
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings.read().clone()
    }

    /// Altera as configurações, aplica o que vale na hora (loudness, monitor)
    /// e salva em disco (se houver caminho).
    pub fn update_settings(&self, update: impl FnOnce(&mut Settings)) -> EngineResult<()> {
        let (before, after) = {
            let mut s = self.inner.settings.write();
            let before = s.clone();
            update(&mut s);
            // Regras da automação seguem o nome dos destinos (renomear, dar nome).
            let (names_before, names_after) = (destination_names(&before), destination_names(&s));
            s.automation
                .sync_destination_names(&names_before, &names_after);
            (before, s.clone())
        };
        self.inner.mixer.set_loudness(after.audio.loudness_config());
        if before.overlays.sources != after.overlays.sources {
            self.inner
                .overlays
                .data
                .set_sources(after.overlays.sources.clone());
        }
        // Externa ligada: as camadas de cada saída valem na hora.
        if before.external != after.external {
            for out in self.inner.external.lock().iter() {
                let layers = match out.kind {
                    ExternalKind::Ndi(i) => after.external.ndi.get(i).map(|o| &o.overlays),
                    ExternalKind::Sdi(i) => after.external.sdi.get(i).map(|o| &o.overlays),
                };
                if let (Some(layers), SinkRef::Mixer(id)) = (layers, out.active.sink) {
                    self.inner
                        .mixer
                        .set_sink_overlays(id, sintonia_core::settings::overlay_mask(layers));
                }
            }
        }
        // Gravação em andamento: as camadas escolhidas valem na hora.
        if before.recording.overlays != after.recording.overlays
            && let Some(active) = self.inner.recording.lock().as_ref()
            && let SinkRef::Mixer(id) = active.sink
        {
            self.inner
                .mixer
                .set_sink_overlays(id, after.recording.overlay_mask());
        }
        if before.vertical != after.vertical
            && let Err(e) = self.inner.apply_vertical(&after.vertical)
        {
            tracing::warn!("saída vertical: {e}");
        }
        if before.overlays.channels != after.overlays.channels {
            for (i, c) in after.overlays.channels.iter().enumerate() {
                self.inner.mixer.set_overlay_effect(i, c.transition());
            }
        }
        if before.overlays.models != after.overlays.models {
            self.inner.update_title_models(&after.overlays.models);
        }
        // A janela na placa só muda ao reabrir o programa.
        if !before.gpu.same_adapter(&after.gpu) {
            self.inner.apply_gpu_mixer(after.gpu.clone());
        }
        let (old_m, new_m) = (&before.audio.monitor, &after.audio.monitor);
        if old_m.enabled != new_m.enabled || old_m.device != new_m.device {
            self.inner.restart_monitor();
        } else if (old_m.volume - new_m.volume).abs() > f32::EPSILON
            && let Some(slot) = self.inner.monitor.lock().as_ref()
        {
            slot.monitor.set_volume(new_m.volume);
        }
        if let Some(path) = &self.inner.settings_path {
            after.save(path)?;
        }
        Ok(())
    }

    /// Estado completo para a interface.
    pub fn snapshot(&self) -> EngineSnapshot {
        self.inner.overlay_tick();
        EngineSnapshot {
            inputs: self.inputs(),
            mixer: self.mixer_status(),
            streams: self.stream_infos(),
            recording: self.recording_info(),
            monitor: self.monitor_info(),
            disk_low: self.inner.disk.lock().low,
            cpu_percent: self.inner.cpu.lock().value,
            multicorder: self.multicorder_infos(),
            playlist_current: self.inner.playlist.lock().current,
            external: self.external_infos(),
            vertical: self.vertical_status(),
        }
    }

    // ------------------------------------------------------------ Externa

    /// Botão "Externa": liga as saídas marcadas (cada NDI e cada SDI).
    /// Retorna quantas começaram; se uma falhar, as outras continuam.
    pub fn start_external(&self) -> EngineResult<usize> {
        if !self.inner.external.lock().is_empty() {
            return Ok(self.inner.external.lock().len());
        }
        let ext = self.inner.settings.read().external.clone();
        let mut kinds = Vec::new();
        let mut errors = Vec::new();
        for (i, out) in ext.ndi.iter().enumerate() {
            if !out.enabled {
                continue;
            }
            if let Some(other) = ext.ndi[..i].iter().find(|o| o.enabled && o.same_name(out)) {
                errors.push(format!(
                    "NDI · {}: o nome já é usado por outra saída (\"{}\")",
                    out.title(),
                    other.title()
                ));
                continue;
            }
            kinds.push(ExternalKind::Ndi(i));
        }
        for (i, out) in ext.sdi.iter().enumerate() {
            if !out.enabled {
                continue;
            }
            if let Some(other) = ext.sdi[..i]
                .iter()
                .find(|o| o.enabled && o.same_connector(out))
            {
                errors.push(format!(
                    "SDI · {}: é o mesmo conector de \"{}\" (escolha outro)",
                    out.title(),
                    other.title()
                ));
                continue;
            }
            kinds.push(ExternalKind::Sdi(i));
        }
        let mut jobs = Vec::new();
        for kind in kinds {
            match self.external_job(&ext, kind) {
                Ok(job) => jobs.push(job),
                Err(e) => errors.push(e),
            }
        }
        if jobs.is_empty() && errors.is_empty() {
            return Err(EngineError::Multiple(
                "ligue uma saída NDI ou SDI na engrenagem ao lado de Externa".into(),
            ));
        }
        let mut started = Vec::new();
        let mut failed: Vec<(String, String)> = errors
            .iter()
            .map(|e| {
                (
                    e.split(':').next().unwrap_or("Externa").to_owned(),
                    e.clone(),
                )
            })
            .collect();
        for job in jobs {
            match self.start_external_job(job) {
                Ok(out) => started.push(out),
                Err((label, text)) => {
                    errors.push(text.clone());
                    failed.push((label, text));
                }
            }
        }
        let n = started.len();
        *self.inner.external.lock() = started;
        // A mesma falha em várias saídas (ex.: sem o NDI Runtime) aparece uma vez.
        let mut seen = std::collections::HashSet::new();
        errors.retain(|e| seen.insert(e.clone()));
        if n == 0 {
            return Err(EngineError::Multiple(errors.join(" · ")));
        }
        *self.inner.external_failed.lock() = failed;
        if !errors.is_empty() {
            tracing::warn!("Externa: {}", errors.join(" · "));
        }
        tracing::info!(saidas = n, "Externa ligada");
        Ok(n)
    }

    /// Nomes das saídas da Externa (NDI pelo nome na rede, SDI pelo nome ou
    /// conector), na ordem da janela, marcadas ou não: o que a automação usa.
    pub fn external_output_names(&self) -> Vec<String> {
        let settings = self.inner.settings.read();
        let ext = &settings.external;
        ext.ndi
            .iter()
            .map(sintonia_core::ndi::NdiOutput::title)
            .chain(ext.sdi.iter().map(sintonia_core::sdi::SdiOutput::title))
            .collect()
    }

    /// Liga uma saída da Externa pelo nome, marcada ou não, mesmo com outras
    /// já no ar ("estou com a Externa ligada e quero o NDI 2 também").
    /// Devolve o nome dela no botão.
    pub fn start_external_output(&self, name: &str) -> EngineResult<String> {
        let ext = self.inner.settings.read().external.clone();
        let kind = external_kind_by_name(&ext, name)?;
        {
            let running = self.inner.external.lock();
            if let Some(o) = running.iter().find(|o| o.kind == kind) {
                return Ok(o.label.clone());
            }
            if let Some(o) = running.iter().find(|o| external_clash(&ext, kind, o.kind)) {
                let what = match kind {
                    ExternalKind::Ndi(_) => "o mesmo nome na rede",
                    ExternalKind::Sdi(_) => "o mesmo conector",
                };
                return Err(EngineError::Multiple(format!(
                    "{}: {what} de \"{}\", que está no ar",
                    name.trim(),
                    o.label
                )));
            }
        }
        let job = self
            .external_job(&ext, kind)
            .map_err(EngineError::Multiple)?;
        let prefix = external_prefix(&ext, kind);
        let out = self
            .start_external_job(job)
            .map_err(|(_, text)| EngineError::Multiple(text))?;
        let label = out.label.clone();
        {
            let mut running = self.inner.external.lock();
            if running.iter().any(|o| o.kind == kind) {
                // Outra chamada ligou a mesma saída enquanto esta abria.
                drop(running);
                self.inner.finish_in_background(out.active);
                return Ok(label);
            }
            running.push(out);
        }
        self.inner
            .external_failed
            .lock()
            .retain(|(l, _)| !l.starts_with(&prefix));
        tracing::info!(saida = %label, "Externa: saída ligada");
        Ok(label)
    }

    /// A saída da Externa com este nome está no ar.
    pub fn is_external_output(&self, name: &str) -> bool {
        let ext = self.inner.settings.read().external.clone();
        external_kind_by_name(&ext, name)
            .is_ok_and(|kind| self.inner.external.lock().iter().any(|o| o.kind == kind))
    }

    /// Desliga uma saída da Externa pelo nome; as outras continuam. Devolve se
    /// ela estava no ar.
    pub fn stop_external_output(&self, name: &str) -> EngineResult<bool> {
        let ext = self.inner.settings.read().external.clone();
        let kind = external_kind_by_name(&ext, name)?;
        let prefix = external_prefix(&ext, kind);
        let (out, none_left) = {
            let mut running = self.inner.external.lock();
            let out = running
                .iter()
                .position(|o| o.kind == kind)
                .map(|i| running.remove(i));
            (out, running.is_empty())
        };
        {
            let mut failed = self.inner.external_failed.lock();
            if none_left {
                // A Externa desligou de vez: as falhas somem do botão.
                failed.clear();
            } else {
                failed.retain(|(l, _)| !l.starts_with(&prefix));
            }
        }
        Ok(match out {
            Some(o) => {
                tracing::info!(saida = %o.label, "Externa: saída desligada");
                self.inner.finish_in_background(o.active);
                true
            }
            None => false,
        })
    }

    /// Monta uma saída da Externa (o que ela mostra, tamanho, conector).
    fn external_job(
        &self,
        ext: &sintonia_core::settings::ExternalSettings,
        kind: ExternalKind,
    ) -> Result<ExternalJob, String> {
        let format = self.inner.format;
        // O que a saída mostra: o Output (com as camadas) ou uma entrada crua.
        let feed_of = |source: ExternalSource,
                       input: &str,
                       overlays: &[bool]|
         -> Result<ExternalFeed, String> {
            match source {
                ExternalSource::Output => Ok(ExternalFeed::Program(
                    sintonia_core::settings::overlay_mask(overlays),
                )),
                ExternalSource::Entrada => self
                    .inputs()
                    .iter()
                    .find(|x| x.title == input && x.has_video)
                    .map(|x| ExternalFeed::Input(x.id))
                    .ok_or_else(|| format!("a entrada \"{input}\" não está aberta")),
            }
        };
        match kind {
            ExternalKind::Ndi(i) => {
                let out = ext
                    .ndi
                    .get(i)
                    .ok_or_else(|| "NDI: a saída não existe mais".to_owned())?;
                let title = out.title();
                if out.name.trim().is_empty() {
                    return Err("NDI: dê um nome na rede para a saída".to_owned());
                }
                let feed = feed_of(out.source, &out.input, &out.overlays)
                    .map_err(|e| format!("NDI · {title}: {e}"))?;
                let (width, height) = out.size(&format);
                let (fps_num, fps_den) = out.rate(&format);
                let quality = if out.is_full(&format) {
                    String::new()
                } else {
                    format!(" · {}", out.quality_label(&format))
                };
                Ok(ExternalJob {
                    kind,
                    label: format!("NDI · {title}{quality}"),
                    target: OutputTarget::Ndi {
                        name: title,
                        width,
                        height,
                        fps_num,
                        fps_den,
                    },
                    feed,
                })
            }
            ExternalKind::Sdi(i) => {
                let out = ext
                    .sdi
                    .get(i)
                    .ok_or_else(|| "SDI: a saída não existe mais".to_owned())?;
                let title = out.title();
                let feed = feed_of(out.source, &out.input, &out.overlays)
                    .map_err(|e| format!("SDI · {title}: {e}"))?;
                let mode = out.resolved_mode(&format);
                let found = sintonia_output::decklink_outputs();
                let (device, persistent_id) = sdi_port(out, found.as_deref());
                Ok(ExternalJob {
                    kind,
                    label: format!("SDI · {title} · {}", mode.label()),
                    target: OutputTarget::DeckLink {
                        device,
                        persistent_id,
                        mode: mode.id.to_owned(),
                        ten_bit: out.ten_bit,
                    },
                    feed,
                })
            }
        }
    }

    /// Abre o pipeline de uma saída da Externa e liga no mixer. No erro,
    /// devolve (nome, texto amigável).
    fn start_external_job(&self, job: ExternalJob) -> Result<ExternalOut, (String, String)> {
        let config = OutputConfig {
            target: job.target,
            encoder: Default::default(),
            format: self.inner.format,
            detail: job.label.clone(),
        };
        match OutputPipeline::start(&config) {
            Ok(pipeline) => {
                let sink = match job.feed {
                    ExternalFeed::Program(mask) => self
                        .inner
                        .mixer
                        .add_sink_with_overlays(pipeline.feeder(), mask),
                    ExternalFeed::Input(id) => {
                        self.inner.mixer.add_input_sink(id, pipeline.feeder())
                    }
                };
                Ok(ExternalOut {
                    kind: job.kind,
                    label: job.label,
                    active: ActiveOutput {
                        pipeline,
                        sink: SinkRef::Mixer(sink),
                    },
                })
            }
            Err(e) => {
                let text = external_error(job.kind, &job.label, &e.to_string());
                Err((job.label, text))
            }
        }
    }

    /// Saídas das placas Blackmagic achadas no computador (`None` enquanto a
    /// primeira busca não terminou). Não bloqueia.
    pub fn sdi_devices(&self) -> Option<Vec<sintonia_core::sdi::SdiDevice>> {
        sintonia_output::decklink_outputs()
    }

    /// Procura de novo as saídas das placas, em segundo plano.
    pub fn refresh_sdi_devices(&self) {
        let spawned = thread::Builder::new()
            .name("sintonia-saidas-sdi".into())
            .spawn(|| {
                sintonia_output::probe_decklink_outputs();
            });
        if let Err(e) = spawned {
            tracing::warn!("não foi possível procurar as saídas SDI: {e}");
        }
    }

    /// Desliga a Externa (em segundo plano).
    pub fn stop_external(&self) {
        self.inner.external_failed.lock().clear();
        let all = std::mem::take(&mut *self.inner.external.lock());
        for out in all {
            self.inner.finish_in_background(out.active);
        }
    }

    pub fn is_external(&self) -> bool {
        !self.inner.external.lock().is_empty()
    }

    pub fn toggle_external(&self) -> EngineResult<()> {
        if self.is_external() {
            self.stop_external();
            Ok(())
        } else {
            self.start_external().map(|_| ())
        }
    }

    /// Cada saída externa ligada: nome e estado (erros com texto amigável).
    /// As que não ligaram (com a Externa no ar) vêm no fim, como erro.
    pub fn external_infos(&self) -> Vec<(String, OutputInfo)> {
        let mut list: Vec<(String, OutputInfo)> = self
            .inner
            .external
            .lock()
            .iter()
            .map(|o| {
                let mut info = o.active.pipeline.info();
                if let OutputState::Error(e) = &info.state {
                    info.note = Some(external_error(o.kind, &o.label, e));
                }
                (o.label.clone(), info)
            })
            .collect();
        for (label, text) in self.inner.external_failed.lock().iter() {
            list.push((
                label.clone(),
                OutputInfo {
                    state: OutputState::Error(text.clone()),
                    note: Some(text.clone()),
                    ..Default::default()
                },
            ));
        }
        list
    }

    // ------------------------------------------------------------ MultiCorder

    /// Inicia o MultiCorder: um arquivo para cada entrada marcada (sinal cru,
    /// sem overlays) e, se marcado, um para o Output. Retorna quantos começaram.
    pub fn start_multicorder(&self) -> EngineResult<usize> {
        if !self.inner.multicorder.lock().is_empty() {
            return Ok(self.inner.multicorder.lock().len());
        }
        let mc = self.inner.settings.read().multicorder.clone();
        let chosen: Vec<(InputId, String, usize)> = self
            .inputs()
            .into_iter()
            .filter(|i| {
                // O gerador de barras também (conferência de sinal e testes).
                mc.inputs.contains(&i.title)
                    && (i.kind.multicorder_records() || i.kind == InputKind::Generator)
                    && (i.has_video || i.has_audio)
            })
            .map(|i| (i.id, i.title, i.number))
            .collect();
        if chosen.is_empty() && !mc.include_output {
            return Err(EngineError::Multiple(
                "nenhuma entrada marcada no MultiCorder (engrenagem ao lado do botão)".into(),
            ));
        }
        std::fs::create_dir_all(&mc.directory).map_err(|source| EngineError::RecordingDir {
            path: mc.directory.clone(),
            source,
        })?;
        let now = chrono::Local::now();
        let stamp = now.format("%Y-%m-%d %H-%M-%S").to_string();
        let ext = mc.container.extension();
        let split = mc
            .split_enabled
            .then(|| Duration::from_secs(u64::from(mc.split_minutes.max(1)) * 60));
        let mut jobs: Vec<(Option<InputId>, String, PathBuf)> = chosen
            .into_iter()
            .map(|(id, title, number)| {
                let name = format!("{stamp} - {number} {}", safe_file_name(&title));
                (Some(id), title, mc.directory.join(format!("{name}.{ext}")))
            })
            .collect();
        if mc.include_output {
            jobs.push((
                None,
                "Output".into(),
                mc.directory.join(format!("{stamp} - Output.{ext}")),
            ));
        }
        let mut started = Vec::new();
        let mut errors = Vec::new();
        for (input, title, path) in jobs {
            let config = OutputConfig {
                target: OutputTarget::File {
                    path: path.clone(),
                    container: mc.container,
                    split,
                },
                encoder: mc.encoder.clone(),
                format: self.inner.format,
                detail: path.display().to_string(),
            };
            match OutputPipeline::start(&config) {
                Ok(pipeline) => {
                    let sink = match input {
                        Some(id) => self.inner.mixer.add_input_sink(id, pipeline.feeder()),
                        None => self.inner.mixer.add_sink(pipeline.feeder()),
                    };
                    started.push(IsoRecording {
                        title,
                        input,
                        active: ActiveOutput {
                            pipeline,
                            sink: SinkRef::Mixer(sink),
                        },
                    });
                }
                Err(e) => errors.push(format!("{title}: {e}")),
            }
        }
        let n = started.len();
        *self.inner.multicorder.lock() = started;
        tracing::info!(gravacoes = n, "MultiCorder iniciado");
        if n == 0 {
            return Err(EngineError::Multiple(errors.join("; ")));
        }
        if !errors.is_empty() {
            tracing::warn!("MultiCorder: {}", errors.join("; "));
        }
        Ok(n)
    }

    /// Para o MultiCorder (os arquivos são finalizados em segundo plano).
    pub fn stop_multicorder(&self) {
        let all = std::mem::take(&mut *self.inner.multicorder.lock());
        self.inner.finish_recordings(
            all.into_iter().map(|r| r.active).collect(),
            RecordingOrigin::MultiCorder,
        );
    }

    pub fn is_multicorder(&self) -> bool {
        !self.inner.multicorder.lock().is_empty()
    }

    /// Botão "MultiCorder".
    pub fn toggle_multicorder(&self) -> EngineResult<()> {
        if self.is_multicorder() {
            self.stop_multicorder();
            Ok(())
        } else {
            self.start_multicorder().map(|_| ())
        }
    }

    /// Cada gravação do MultiCorder: entrada e estado.
    pub fn multicorder_infos(&self) -> Vec<(String, OutputInfo)> {
        self.inner
            .multicorder
            .lock()
            .iter()
            .map(|r| (r.title.clone(), r.active.pipeline.info()))
            .collect()
    }

    // ------------------------------------------------------------ PlayList

    pub fn playlist(&self) -> PlaylistStatus {
        self.inner.playlist.lock().status()
    }

    /// Troca os itens da lista escolhida (a janela edita e manda a lista inteira).
    pub fn set_playlist_items(&self, items: Vec<PlaylistItem>) {
        let mut pl = self.inner.playlist.lock();
        if let Some(cur) = pl.current
            && pl.playing == pl.selected
        {
            // O item no ar continua no ar se ainda estiver na lista.
            let on_air = pl.selected().items.get(cur).map(|i| i.input);
            pl.current = on_air.and_then(|id| items.iter().position(|i| i.input == id));
        }
        pl.selected_mut().items = items;
    }

    pub fn set_playlist_options(&self, options: PlaylistOptions) {
        self.inner.playlist.lock().selected_mut().options = options;
    }

    /// Inicia a lista escolhida no item `from` (0 = o primeiro). Se outra lista
    /// estava tocando, ela para e esta assume.
    pub fn playlist_start(&self, from: usize) {
        let clear = {
            let mut pl = self.inner.playlist.lock();
            if pl.selected().items.is_empty() {
                return;
            }
            pl.current = None;
            pl.playing = pl.selected;
            pl.selected().options.clear_overlays
        };
        if clear {
            // A PlayList, como a automação, tira também as camadas travadas.
            self.inner.overlay_out_everything();
        }
        self.inner.play_playlist_item(from);
    }

    /// Escolhe a lista `index` e a inicia do primeiro item (automação, atalhos).
    pub fn playlist_start_named(&self, name: &str) -> EngineResult<()> {
        let index = self.inner.playlist.lock().find(name).ok_or_else(|| {
            EngineError::InvalidCapture(format!("PlayList \"{name}\" não existe"))
        })?;
        if self.inner.playlist.lock().lists[index].items.is_empty() {
            return Err(EngineError::InvalidCapture(format!(
                "a PlayList \"{name}\" está vazia"
            )));
        }
        self.playlist_select(index);
        self.playlist_start(0);
        Ok(())
    }

    /// Escolhe a lista pelo nome, sem tocar (fica pronta para o botão PlayList).
    pub fn playlist_select_named(&self, name: &str) -> EngineResult<()> {
        let index = self.inner.playlist.lock().find(name).ok_or_else(|| {
            EngineError::InvalidCapture(format!("PlayList \"{name}\" não existe"))
        })?;
        self.playlist_select(index);
        Ok(())
    }

    /// Escolhe a lista que a janela mostra e o Iniciar executa (não para a que toca).
    pub fn playlist_select(&self, index: usize) {
        let mut pl = self.inner.playlist.lock();
        if index < pl.lists.len() {
            pl.selected = index;
        }
    }

    /// Cria uma lista vazia com o nome dado (ou "PlayList N") e a escolhe.
    pub fn playlist_add(&self, name: &str) -> usize {
        let mut pl = self.inner.playlist.lock();
        let base = if name.trim().is_empty() {
            "PlayList"
        } else {
            name.trim()
        };
        let name = pl.fresh_name(base);
        pl.lists.push(Playlist::new(name));
        pl.selected = pl.lists.len() - 1;
        pl.selected
    }

    /// Copia a lista `index` ("Nome (cópia)") e escolhe a cópia.
    pub fn playlist_duplicate(&self, index: usize) {
        let mut pl = self.inner.playlist.lock();
        let Some(mut copy) = pl.lists.get(index).cloned() else {
            return;
        };
        copy.name = pl.fresh_name(&format!("{} (cópia)", copy.name));
        pl.lists.insert(index + 1, copy);
        if pl.current.is_some() && pl.playing > index {
            pl.playing += 1;
        }
        pl.selected = index + 1;
    }

    /// Renomeia a lista `index` (nome vazio ou repetido é recusado).
    pub fn playlist_rename(&self, index: usize, name: &str) -> EngineResult<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(EngineError::InvalidCapture(
                "o nome não pode ficar vazio".into(),
            ));
        }
        let mut pl = self.inner.playlist.lock();
        if pl.find(name).is_some_and(|i| i != index) {
            return Err(EngineError::InvalidCapture(format!(
                "já existe uma PlayList \"{name}\""
            )));
        }
        if let Some(l) = pl.lists.get_mut(index) {
            l.name = name.to_owned();
        }
        Ok(())
    }

    /// Exclui a lista `index` (sempre fica pelo menos uma). Se ela tocava, para.
    pub fn playlist_remove(&self, index: usize) {
        let mut pl = self.inner.playlist.lock();
        if index >= pl.lists.len() {
            return;
        }
        if pl.current.is_some() {
            if pl.playing == index {
                pl.current = None;
                pl.ends_at = None;
            } else if pl.playing > index {
                pl.playing -= 1;
            }
        }
        pl.lists.remove(index);
        if pl.lists.is_empty() {
            pl.lists.push(Playlist::new("PlayList 1"));
        }
        if pl.selected >= index && pl.selected > 0 {
            pl.selected -= 1;
        }
        pl.selected = pl.selected.min(pl.lists.len() - 1);
    }

    /// Todas as listas (para salvar no preset).
    pub fn playlists(&self) -> Vec<Playlist> {
        self.inner.playlist.lock().lists.clone()
    }

    /// Troca todas as listas (abrir preset). Para o que estiver tocando.
    pub fn set_playlists(&self, lists: Vec<Playlist>, selected: usize) {
        let mut pl = self.inner.playlist.lock();
        pl.current = None;
        pl.ends_at = None;
        pl.lists = if lists.is_empty() {
            vec![Playlist::new("PlayList 1")]
        } else {
            lists
        };
        pl.selected = selected.min(pl.lists.len() - 1);
        pl.playing = pl.selected;
    }

    pub fn playlist_stop(&self) {
        let mut pl = self.inner.playlist.lock();
        pl.current = None;
        pl.ends_at = None;
    }

    pub fn playlist_next(&self) {
        let next = {
            let pl = self.inner.playlist.lock();
            pl.current
                .map_or(Some(0), |c| pl.playing().next_index(c).or(Some(0)))
        };
        if let Some(i) = next {
            self.inner.play_playlist_item(i);
        }
    }

    pub fn playlist_prev(&self) {
        let prev = {
            let pl = self.inner.playlist.lock();
            pl.current
                .and_then(|c| pl.playing().prev_index(c))
                .or(Some(0))
        };
        if let Some(i) = prev {
            self.inner.play_playlist_item(i);
        }
    }

    /// Botão "PlayList": inicia do primeiro item ou para.
    pub fn toggle_playlist(&self) {
        if self.inner.playlist.lock().current.is_some() {
            self.playlist_stop();
        } else {
            self.playlist_start(0);
        }
    }

    // ------------------------------------------------------------ overlays

    /// Modelos do Composer e fontes de dados.
    pub fn overlay_settings(&self) -> OverlaySettings {
        self.inner.settings.read().overlays.clone()
    }

    /// Salva modelos e fontes (as fontes novas ou alteradas são buscadas).
    pub fn save_overlay_settings(&self, overlays: OverlaySettings) -> EngineResult<()> {
        self.update_settings(|s| s.overlays = overlays)
    }

    // ---- camadas de overlay (como no vMix)

    // Camada travada (Configurações → Camadas de overlay): os métodos públicos abaixo são
    // os do operador (tela e API) e recusam mexer nela; a automação usa os
    // caminhos internos (`Inner::overlay_out`, `mixer.overlay_in`).

    /// A camada `channel` (0 a 3) está travada: só a automação (e a PlayList, que tira) mexe nela.
    pub fn overlay_locked(&self, channel: usize) -> bool {
        self.inner.layer_locked(channel)
    }

    /// Camada travada (0 a 3) em que a entrada está, no Output ou só no Preview.
    pub fn input_locked_layer(&self, id: InputId) -> Option<usize> {
        self.inner.input_locked_layer(id)
    }

    fn check_layer(&self, channel: usize) -> EngineResult<()> {
        if self.inner.layer_locked(channel) {
            return Err(EngineError::LayerLocked(channel + 1));
        }
        Ok(())
    }

    /// Erro se a entrada estiver numa camada travada (remover, textos do título).
    fn check_input_unlocked(&self, id: InputId) -> EngineResult<()> {
        match self.inner.input_locked_layer(id) {
            Some(ch) => Err(EngineError::InputInLockedLayer {
                title: self
                    .inputs()
                    .into_iter()
                    .find(|i| i.id == id)
                    .map_or_else(|| "A entrada".to_owned(), |i| i.title),
                layer: ch + 1,
            }),
            None => Ok(()),
        }
    }

    /// Botão 1–4 da entrada (clique esquerdo): entra na camada do Output com o
    /// efeito dela; se já está, sai (títulos fazem a animação de saída antes).
    pub fn overlay_toggle_input(&self, channel: usize, id: InputId) -> EngineResult<()> {
        self.check_layer(channel)?;
        let on_air = self
            .inner
            .mixer
            .overlays()
            .get(channel)
            .is_some_and(|o| o.input == Some(id) && !o.leaving);
        if on_air {
            self.inner.overlay_out(channel);
        } else {
            self.inner.mixer.overlay_in(channel, id);
        }
        Ok(())
    }

    /// Botão 1–4 da entrada (clique direito): só no Preview; entra no Output
    /// na próxima transição.
    pub fn overlay_preview_toggle(&self, channel: usize, id: InputId) -> EngineResult<()> {
        self.check_layer(channel)?;
        self.inner.mixer.overlay_preview_toggle(channel, id);
        Ok(())
    }

    /// Tira a camada `channel` (0 a 3) do ar.
    pub fn overlay_out(&self, channel: usize) -> EngineResult<()> {
        self.check_layer(channel)?;
        self.inner.overlay_out(channel);
        Ok(())
    }

    /// Tira todas as camadas do ar, menos as travadas (botão, menu e API). A
    /// automação e a PlayList tiram também as travadas (`overlay_out_everything`).
    pub fn overlay_out_all(&self) {
        for ch in 0..OVERLAY_CHANNELS {
            if !self.inner.layer_locked(ch) {
                self.inner.overlay_out(ch);
            }
        }
    }

    // ---- títulos

    /// Adiciona uma entrada de Título com o modelo `model_id` do Composer.
    pub fn add_title_input(&self, model_id: u32) -> EngineResult<InputId> {
        let model = self
            .overlay_settings()
            .model(model_id)
            .cloned()
            .ok_or(EngineError::ModelNotFound(model_id))?;
        let mut entry = TitleEntry::new(
            self.inner.format,
            model,
            &self.inner.overlays.data,
            &self.inner.overlays.feeds,
        )
        .map_err(EngineError::Title)?;
        entry.use_model_bindings(&self.inner.overlays.data);
        Ok(self.register_title(entry, model_id))
    }

    /// Coloca um título já criado no mixer e na lista.
    fn register_title(&self, entry: TitleEntry, model_id: u32) -> InputId {
        let id = entry.id();
        self.inner.mixer.add_source(id, entry.source_handle());
        self.inner.inputs.write().push(InputEntry {
            input: Source::Title(Box::new(entry)),
            // "Play" de um título é a animação de entrada ao ir para o Output.
            auto_play: true,
            auto_pause: false,
            audio_from: None,
            layers_audio: false,
            origin: PresetSource::Titulo {
                model: model_id,
                texts: BTreeMap::new(),
                bindings: BTreeMap::new(),
            },
            collapsed: false,
            category: None,
            click: ClickAction::Preview,
        });
        self.inner.refresh_feeds();
        id
    }

    /// Campos, textos e ligações de um título (para o Editor de título).
    pub fn title_fields(&self, id: InputId) -> Option<TitleFields> {
        let inputs = self.inner.inputs.read();
        let entry = inputs.iter().find(|e| e.input.id() == id)?;
        Some(entry.input.as_title()?.fields(&self.inner.overlays.data))
    }

    /// Troca o texto digitado dos campos de um título (aparece na hora). Recusa
    /// se o título estiver numa camada travada.
    pub fn set_title_text(&self, id: InputId, typed: BTreeMap<String, String>) -> EngineResult<()> {
        self.check_input_unlocked(id)?;
        self.set_title_text_now(id, typed);
        Ok(())
    }

    /// Sem olhar a trava (abrir preset: as entradas acabaram de nascer).
    pub(crate) fn set_title_text_now(&self, id: InputId, typed: BTreeMap<String, String>) {
        let data = &self.inner.overlays.data;
        if let Some(t) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
            .and_then(|e| e.input.as_title_mut())
        {
            t.set_typed(typed, data);
        }
    }

    /// Liga (ou desliga, com `None`) um campo do título a uma coluna de fonte
    /// de dados. Recusa se o título estiver numa camada travada.
    pub fn set_title_binding(
        &self,
        id: InputId,
        field: &str,
        binding: Option<FieldBinding>,
    ) -> EngineResult<()> {
        self.check_input_unlocked(id)?;
        self.set_title_binding_now(id, field, binding);
        Ok(())
    }

    /// Sem olhar a trava (abrir preset).
    pub(crate) fn set_title_binding_now(
        &self,
        id: InputId,
        field: &str,
        binding: Option<FieldBinding>,
    ) {
        let data = &self.inner.overlays.data;
        if let Some(t) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
            .and_then(|e| e.input.as_title_mut())
        {
            t.set_binding(field, binding, data);
        }
    }

    /// Prende os campos do título ligados à fonte `source` numa linha (`Some`),
    /// que não muda com ◀ ▶, avanço automático nem automação; `None` volta a
    /// acompanhar a linha atual da fonte. Recusa se o título estiver numa
    /// camada travada.
    pub fn set_title_source_row(
        &self,
        id: InputId,
        source: u32,
        row: Option<usize>,
    ) -> EngineResult<()> {
        self.check_input_unlocked(id)?;
        let data = &self.inner.overlays.data;
        if let Some(t) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
            .and_then(|e| e.input.as_title_mut())
        {
            t.set_source_row(source, row, data);
        }
        Ok(())
    }

    // ---- fontes de dados

    /// Próxima linha da fonte (os títulos ligados a ela trocam na hora).
    pub fn data_next_row(&self, source: u32) {
        self.inner.overlays.data.next_row(source);
        self.inner.refresh_titles();
    }

    pub fn data_prev_row(&self, source: u32) {
        self.inner.overlays.data.prev_row(source);
        self.inner.refresh_titles();
    }

    pub fn data_select_row(&self, source: u32, row: usize) {
        self.inner.overlays.data.select_row(source, row);
        self.inner.refresh_titles();
    }

    /// Pede o desenho de um modelo para a tela do Composer.
    pub fn composer_render(&self, model: OverlayModel, values: HashMap<String, String>) {
        self.inner.overlays.composer_render(model, values);
    }

    /// Toca a animação do modelo na tela do Composer, como numa camada de
    /// overlay: entrada, alguns segundos no ar e saída. `repeat` recomeça
    /// sozinho até [`Self::composer_stop`]; já tocando, só troca o `repeat`.
    pub fn composer_play(&self, repeat: bool) {
        if let Some(c) = self.inner.overlays.composer() {
            c.play(repeat);
        }
    }

    /// Para a animação: a tela do Composer volta a mostrar o modelo parado.
    pub fn composer_stop(&self) {
        if let Some(c) = self.inner.overlays.composer() {
            c.stop();
        }
    }

    /// A tela do Composer está tocando a animação.
    pub fn composer_playing(&self) -> bool {
        self.inner
            .overlays
            .composer()
            .is_some_and(sintonia_overlay::StillRenderer::is_playing)
    }

    /// O Composer fechou: a prévia para de redesenhar (vídeo, letreiro).
    pub fn composer_idle(&self) {
        if let Some(c) = self.inner.overlays.composer() {
            c.idle();
        }
    }

    /// Último desenho do Composer.
    pub fn composer_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.inner
            .overlays
            .composer_slot()
            .and_then(|s| s.latest_with_seq())
    }

    /// Fontes instaladas no computador para os títulos, uma por estilo
    /// ("Gotham Bold", "Gotham Thin"…), em ordem de família e peso. `None`
    /// enquanto a busca (em segundo plano) não terminou; não espera.
    pub fn system_fonts(&self) -> Option<&'static [String]> {
        sintonia_overlay::system_font_families()
    }

    /// A fonte `name` (um estilo da lista ou só a família, como modelos
    /// antigos guardam) está instalada? `None` enquanto a busca não terminou.
    pub fn system_font_installed(&self, name: &str) -> Option<bool> {
        sintonia_overlay::system_font_installed(name)
    }

    /// Muda quando os registros ou o estado de alguma fonte de dados mudam.
    pub fn data_version(&self) -> u64 {
        self.inner.overlays.data.version()
    }

    pub fn data_status(&self, id: u32) -> Option<DataSourceStatus> {
        self.inner.overlays.data.status(id)
    }

    /// Busca a fonte de dados agora.
    pub fn refresh_data_source(&self, id: u32) {
        self.inner.overlays.data.refresh(id);
    }

    // ------------------------------------------------------------ entradas

    /// Adiciona um arquivo (vídeo, imagem ou áudio) como nova entrada.
    pub fn add_file_input(&self, path: &Path) -> EngineResult<InputId> {
        let input = FileInput::open(path, self.inner.format)?;
        Ok(self.register_file(input, path))
    }

    /// Coloca um arquivo já aberto no mixer e na lista.
    fn register_file(&self, input: FileInput, path: &Path) -> InputId {
        let id = input.id();
        let kind = input.kind();
        let handle = input.source_handle();
        // Áudio puro (trilha sonora) fica sempre no master; vídeo segue o vídeo.
        handle.controls.set_follow_video(kind != InputKind::Audio);
        self.inner.mixer.add_source(id, handle);
        self.inner.inputs.write().push(InputEntry {
            input: Source::File(input),
            auto_play: kind != InputKind::Image,
            auto_pause: kind != InputKind::Image,
            audio_from: None,
            layers_audio: false,
            origin: PresetSource::Arquivo {
                path: path.to_owned(),
            },
            collapsed: false,
            category: None,
            click: ClickAction::Preview,
        });
        self.inner.refresh_feeds();
        id
    }

    // ------------------------------------------------------------ captura

    /// Procura os dispositivos de novo (reinicia o monitor e a descoberta NDI),
    /// em segundo plano. A lista fica vazia por alguns instantes.
    pub fn refresh_devices(&self) {
        let old = self.inner.devices.lock().take();
        let weak = Arc::downgrade(&self.inner);
        let spawned = thread::Builder::new()
            .name("sintonia-dispositivos".into())
            .spawn(move || {
                drop(old);
                let watcher = DeviceWatcher::start();
                if let Some(inner) = weak.upgrade()
                    && !inner.stop.load(Ordering::Acquire)
                {
                    *inner.devices.lock() = Some(watcher);
                }
                sintonia_output::probe_audio_outputs();
                sintonia_output::probe_decklink_outputs();
            });
        if let Err(e) = spawned {
            tracing::warn!("não foi possível procurar dispositivos: {e}");
        }
    }

    /// O monitor de dispositivos já terminou de iniciar.
    pub fn devices_ready(&self) -> bool {
        self.inner.devices.lock().is_some()
    }

    /// Câmeras, placas Blackmagic, fontes NDI e dispositivos de áudio presentes
    /// agora (a lista acompanha o que é plugado/desplugado e o que aparece na rede).
    pub fn capture_devices(&self) -> Vec<CaptureDevice> {
        let list = match self.inner.devices.lock().as_ref() {
            Some(w) => w.devices(),
            None => return Vec::new(),
        };
        let mut handles = self.inner.device_handles.lock();
        handles.clear();
        let mut out = Vec::with_capacity(list.len());
        for (device, handle) in list {
            out.push(device.clone());
            handles.insert(device.key.clone(), (device, handle));
        }
        out
    }

    fn device(&self, key: &str) -> EngineResult<(CaptureDevice, DeviceHandle)> {
        if let Some(found) = self.inner.device_handles.lock().get(key) {
            return Ok(found.clone());
        }
        // A lista pode ter mudado desde a última consulta: atualiza e tenta de novo.
        self.capture_devices();
        self.inner
            .device_handles
            .lock()
            .get(key)
            .cloned()
            .ok_or_else(|| EngineError::DeviceNotFound(key.to_owned()))
    }

    /// Adiciona uma entrada ao vivo: câmera (USB, virtual), Blackmagic, NDI,
    /// microfone/placa de som ou gerador, com o áudio escolhido.
    ///
    /// Abre o dispositivo na thread atual (pode levar centenas de ms): a
    /// interface usa [`Engine::request_capture_input`].
    pub fn add_capture_input(&self, request: &CaptureRequest) -> EngineResult<InputId> {
        let prepared = self.prepare_capture(request)?;
        let input = CaptureInput::open(prepared.spec.clone(), self.inner.format)?;
        self.register_capture(input, &prepared)
    }

    /// Como [`Engine::add_capture_input`], mas abre o dispositivo em segundo
    /// plano. O resultado chega por [`Engine::take_capture_results`].
    pub fn request_capture_input(&self, request: &CaptureRequest) -> EngineResult<()> {
        let prepared = self.prepare_capture(request)?;
        let format = self.inner.format;
        let weak = Arc::downgrade(&self.inner);
        self.inner.capture_pending.fetch_add(1, Ordering::AcqRel);
        let spawned = thread::Builder::new()
            .name("sintonia-abrir-captura".into())
            .spawn(move || {
                let opened = CaptureInput::open(prepared.spec.clone(), format);
                if let Some(inner) = weak.upgrade() {
                    inner.capture_opened.lock().push((prepared, opened));
                    inner.capture_pending.fetch_sub(1, Ordering::AcqRel);
                }
            });
        if let Err(e) = spawned {
            self.inner.capture_pending.fetch_sub(1, Ordering::AcqRel);
            return Err(EngineError::InvalidCapture(format!(
                "não foi possível abrir: {e}"
            )));
        }
        Ok(())
    }

    /// Entradas ao vivo sendo abertas em segundo plano.
    pub fn capture_pending(&self) -> usize {
        self.inner.capture_pending.load(Ordering::Acquire)
    }

    /// Registra as entradas abertas em segundo plano e devolve o resultado de
    /// cada pedido (título, id ou mensagem de erro). Chamada rápida.
    pub fn take_capture_results(&self) -> Vec<(String, Result<InputId, String>)> {
        let opened = std::mem::take(&mut *self.inner.capture_opened.lock());
        opened
            .into_iter()
            .map(|(prepared, result)| {
                let title = prepared.spec.title.clone();
                let result = result
                    .map_err(EngineError::from)
                    .and_then(|input| self.register_capture(input, &prepared))
                    .map_err(|e| {
                        // Blackmagic no automático que não abriu: quase sempre é a
                        // placa que não detecta o formato (Intensity Pro e antigas).
                        let auto_card = prepared.spec.kind == InputKind::Blackmagic
                            && !matches!(prepared.spec.video, Some(LiveVideo::Card { ref mode, .. }) if !mode.is_empty());
                        if auto_card {
                            format!(
                                "{e}. Esta placa pode não detectar o formato sozinha: em \
                                 Adicionar Entrada → Blackmagic, escolha o Formato do sinal \
                                 igual ao da câmera (ex.: 1080i 59,94) e a Conexão (HDMI/SDI)."
                            )
                        } else {
                            e.to_string()
                        }
                    });
                (title, result)
            })
            .collect()
    }

    /// Câmera: o modo a pedir (o escolhido ou o melhor para o projeto) e a
    /// receita do preset (guarda a escolha, não o modo resolvido: em outro
    /// projeto o automático escolhe de novo).
    fn camera_video(
        &self,
        dev: &CaptureDevice,
        handle: DeviceHandle,
        setting: &CameraSetting,
    ) -> EngineResult<(LiveVideo, PresetVideo)> {
        let mode = sintonia_core::camera::resolve(&dev.modes, setting, &self.inner.format);
        if mode.is_none() && !setting.is_auto() && !dev.modes.is_empty() {
            return Err(EngineError::InvalidCapture(format!(
                "{} não oferece {} — escolha outro tamanho, fps ou formato",
                dev.name,
                setting.label()
            )));
        }
        tracing::info!(
            camera = %dev.name,
            pedido = %setting.label(),
            modo = %mode.map_or_else(|| "o do sistema".to_owned(), |m| m.label()),
            "formato da câmera"
        );
        let recipe = PresetVideo::Dispositivo {
            key: dev.key.clone(),
            name: dev.name.clone(),
            ndi: false,
            modo: String::new(),
            conexao: String::new(),
            captura: *setting,
            qualidade_ndi: Default::default(),
        };
        Ok((
            LiveVideo::Camera {
                device: handle,
                mode,
            },
            recipe,
        ))
    }

    /// Valida o pedido e resolve os dispositivos (rápido, sem abrir nada).
    fn prepare_capture(&self, request: &CaptureRequest) -> EngineResult<PreparedCapture> {
        if !request.is_valid() {
            return Err(EngineError::InvalidCapture(
                "escolha um vídeo ou um dispositivo de áudio".into(),
            ));
        }
        let mut names: Vec<String> = Vec::new();
        let mut video_recipe = None;
        let (kind, video) = match &request.video {
            None => (InputKind::AudioDevice, None),
            Some(VideoChoice::ColorBars) => {
                names.push("Barras de cor".into());
                video_recipe = Some(PresetVideo::Barras);
                (InputKind::Generator, Some(LiveVideo::ColorBars))
            }
            Some(VideoChoice::Screen { monitor, cursor }) => {
                names.push(format!("Tela {}", monitor + 1));
                video_recipe = Some(PresetVideo::Tela {
                    monitor: *monitor,
                    cursor: *cursor,
                });
                (
                    InputKind::Screen,
                    Some(LiveVideo::Screen {
                        monitor: *monitor,
                        cursor: *cursor,
                    }),
                )
            }
            Some(VideoChoice::Browser {
                url,
                width,
                height,
                transparent,
            }) => {
                if !sintonia_media::browser::available() {
                    return Err(EngineError::InvalidCapture(
                        sintonia_media::browser::NAO_INSTALADO.to_owned(),
                    ));
                }
                let url = sintonia_core::navegador::completar_url(url);
                let format = self.inner.format;
                let lado = |pedido: u32, projeto: u32| {
                    if pedido == 0 {
                        projeto
                    } else {
                        pedido.clamp(16, sintonia_core::navegador::MAIOR_LADO)
                    }
                };
                names.push(browser_label(&url));
                video_recipe = Some(PresetVideo::Navegador {
                    url: url.clone(),
                    largura: *width,
                    altura: *height,
                    transparente: *transparent,
                });
                (
                    InputKind::Browser,
                    Some(LiveVideo::Browser(sintonia_media::BrowserSpec {
                        inicio: sintonia_core::navegador::Inicio {
                            url,
                            largura: lado(*width, format.width),
                            altura: lado(*height, format.height),
                            fps: format.fps().round().clamp(1.0, 60.0) as u32,
                            transparente: *transparent,
                        },
                        gpu: false,
                    })),
                )
            }
            Some(VideoChoice::Url(url)) => {
                sintonia_core::capture::validate_stream_url(url)
                    .map_err(EngineError::InvalidCapture)?;
                names.push(stream_label(url));
                video_recipe = Some(PresetVideo::Stream {
                    url: url.trim().to_owned(),
                });
                (
                    InputKind::Stream,
                    Some(LiveVideo::Url(url.trim().to_owned())),
                )
            }
            Some(VideoChoice::NdiSource {
                name,
                address,
                quality,
            }) => {
                let label = if name.trim().is_empty() {
                    address.trim()
                } else {
                    name.trim()
                };
                names.push(format!("{label} (NDI)"));
                video_recipe = Some(PresetVideo::Ndi {
                    name: name.trim().to_owned(),
                    address: address.trim().to_owned(),
                    qualidade: *quality,
                });
                (
                    InputKind::Ndi,
                    Some(LiveVideo::NdiName {
                        name: name.trim().to_owned(),
                        address: address.trim().to_owned(),
                        quality: *quality,
                    }),
                )
            }
            Some(VideoChoice::Ndi { key, quality }) => {
                let (dev, handle) = self.device(key)?;
                if dev.category != DeviceCategory::Ndi {
                    return Err(EngineError::InvalidCapture(format!(
                        "{} não é uma fonte NDI",
                        dev.name
                    )));
                }
                names.push(dev.describe());
                video_recipe = Some(PresetVideo::Dispositivo {
                    key: dev.key.clone(),
                    name: dev.name.clone(),
                    ndi: true,
                    modo: String::new(),
                    conexao: String::new(),
                    captura: CameraSetting::AUTO,
                    qualidade_ndi: *quality,
                });
                (
                    InputKind::Ndi,
                    Some(LiveVideo::Ndi {
                        device: handle,
                        quality: *quality,
                    }),
                )
            }
            Some(VideoChoice::Camera { key, setting }) => {
                let (dev, handle) = self.device(key)?;
                if dev.category != DeviceCategory::Camera {
                    return Err(EngineError::InvalidCapture(format!(
                        "{} não é uma câmera",
                        dev.name
                    )));
                }
                names.push(dev.describe());
                let (video, recipe) = self.camera_video(&dev, handle, setting)?;
                video_recipe = Some(recipe);
                (InputKind::Camera, Some(video))
            }
            Some(VideoChoice::Device(key)) => {
                let (dev, handle) = self.device(key)?;
                if dev.category == DeviceCategory::Camera {
                    // Câmera sem escolha: o melhor modo para o projeto.
                    names.push(dev.describe());
                    let (video, recipe) = self.camera_video(&dev, handle, &CameraSetting::AUTO)?;
                    video_recipe = Some(recipe);
                    (InputKind::Camera, Some(video))
                } else {
                    if dev.category == DeviceCategory::Audio {
                        return Err(EngineError::InvalidCapture(format!(
                            "{} é um dispositivo de áudio, não de vídeo",
                            dev.name
                        )));
                    }
                    names.push(dev.describe());
                    video_recipe = Some(PresetVideo::Dispositivo {
                        key: dev.key.clone(),
                        name: dev.name.clone(),
                        ndi: dev.category == DeviceCategory::Ndi,
                        modo: String::new(),
                        conexao: String::new(),
                        captura: CameraSetting::AUTO,
                        qualidade_ndi: Default::default(),
                    });
                    (dev.category.input_kind(), Some(LiveVideo::Device(handle)))
                }
            }
            Some(VideoChoice::Blackmagic {
                key,
                mode,
                connection,
            }) => {
                let (dev, handle) = self.device(key)?;
                if dev.category != DeviceCategory::Blackmagic {
                    return Err(EngineError::InvalidCapture(format!(
                        "{} não é uma placa Blackmagic",
                        dev.name
                    )));
                }
                names.push(dev.describe());
                video_recipe = Some(PresetVideo::Dispositivo {
                    key: dev.key.clone(),
                    name: dev.name.clone(),
                    ndi: false,
                    modo: mode.trim().to_owned(),
                    conexao: connection.trim().to_owned(),
                    captura: CameraSetting::AUTO,
                    qualidade_ndi: Default::default(),
                });
                (
                    dev.category.input_kind(),
                    Some(LiveVideo::Card {
                        device: handle,
                        mode: mode.trim().to_owned(),
                        connection: connection.trim().to_owned(),
                    }),
                )
            }
        };
        let mut audio_recipe = PresetAudio::Nenhum;
        let audio = match &request.audio {
            AudioChoice::None => None,
            AudioChoice::Input(from) => {
                if !self
                    .inner
                    .inputs
                    .read()
                    .iter()
                    .any(|e| e.input.id() == *from)
                {
                    return Err(EngineError::InputNotFound(*from));
                }
                None
            }
            AudioChoice::Embedded => {
                audio_recipe = PresetAudio::Embutido;
                Some(LiveAudio::Embedded)
            }
            AudioChoice::Tone => {
                names.push("Tom 1 kHz".into());
                audio_recipe = PresetAudio::Tom;
                Some(LiveAudio::Tone)
            }
            AudioChoice::Device(key) => {
                let (dev, handle) = self.device(key)?;
                if dev.category != DeviceCategory::Audio {
                    return Err(EngineError::InvalidCapture(format!(
                        "{} não é um dispositivo de áudio",
                        dev.name
                    )));
                }
                names.push(dev.describe());
                audio_recipe = PresetAudio::Dispositivo {
                    key: dev.key.clone(),
                    name: dev.name.clone(),
                };
                Some(LiveAudio::Device(handle))
            }
        };
        let kind = if video.is_none() && matches!(audio, Some(LiveAudio::Tone)) {
            InputKind::Generator
        } else {
            kind
        };
        let title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                names
                    .first()
                    .map(|n| n.split(" (").next().unwrap_or(n).to_owned())
                    .unwrap_or_else(|| kind.label().to_owned())
            });
        let audio_from = match request.audio {
            AudioChoice::Input(from) => Some(from),
            _ => None,
        };
        Ok(PreparedCapture {
            has_video: video.is_some(),
            spec: LiveSpec {
                kind,
                title,
                device: (!names.is_empty()).then(|| names.join(" + ")),
                video,
                audio,
            },
            audio_from,
            recipe: PresetSource::AoVivo {
                video: video_recipe,
                audio: audio_recipe,
            },
        })
    }

    /// Coloca a entrada aberta no mixer e na lista (rápido).
    fn register_capture(
        &self,
        input: CaptureInput,
        prepared: &PreparedCapture,
    ) -> EngineResult<InputId> {
        let id = input.id();
        let handle = input.source_handle();
        // Com vídeo, o áudio segue o vídeo (só soa no ar); áudio puro (microfone,
        // tom) fica sempre no master.
        handle.controls.set_follow_video(prepared.has_video);
        self.inner.mixer.add_source(id, handle);
        self.inner.inputs.write().push(InputEntry {
            input: Source::Live(input),
            auto_play: false,
            auto_pause: false,
            audio_from: None,
            layers_audio: false,
            origin: prepared.recipe.clone(),
            collapsed: false,
            category: None,
            click: ClickAction::Preview,
        });
        self.inner.refresh_feeds();
        if let Some(from) = prepared.audio_from
            && let Err(e) = self.set_audio_source(id, Some(from))
        {
            self.remove_input_now(id);
            return Err(e);
        }
        Ok(id)
    }

    /// Faz a entrada `id` usar o áudio da entrada `from` (ou o próprio, com `None`).
    ///
    /// Várias entradas podem usar o mesmo áudio (ex.: 3 câmeras e 1 microfone):
    /// ele sai uma vez só, no canal de `from` (volume, mudo e medidor dele), e
    /// fica no ar enquanto qualquer uma delas estiver no ar — trocar entre essas
    /// câmeras não corta o som.
    ///
    /// Títulos também: o som de qualquer entrada (câmera, placa, NDI, VT,
    /// microfone) vai junto com o título no ar. Se `from` já usa o áudio de
    /// outra, o vínculo vai direto para essa outra.
    pub fn set_audio_source(&self, id: InputId, from: Option<InputId>) -> EngineResult<()> {
        let own =
            || EngineError::InvalidCapture("uma entrada não pode usar o próprio áudio".into());
        if from == Some(id) {
            return Err(own());
        }
        let from = {
            let mut inputs = self.inner.inputs.write();
            let index_of =
                |inputs: &[InputEntry], id: InputId| inputs.iter().position(|e| e.input.id() == id);
            let target = index_of(&inputs, id).ok_or(EngineError::InputNotFound(id))?;
            // A fonte já usa o áudio de outra (câmera + microfone): o som de
            // verdade é o dessa outra (título com o som da câmera = o microfone).
            let from = match from {
                Some(f) => {
                    let src = index_of(&inputs, f).ok_or(EngineError::InputNotFound(f))?;
                    Some(inputs[src].audio_from.unwrap_or(f))
                }
                None => None,
            };
            if from == Some(id) {
                return Err(own());
            }
            if let Some(from) = from {
                let src = index_of(&inputs, from).ok_or(EngineError::InputNotFound(from))?;
                if matches!(inputs[src].input, Source::Title(_)) {
                    return Err(EngineError::InvalidCapture(
                        "o som não pode vir de um título".into(),
                    ));
                }
                if inputs.iter().any(|e| e.audio_from == Some(id)) {
                    return Err(EngineError::InvalidCapture(
                        "outras entradas usam o áudio desta; tire o vínculo delas antes".into(),
                    ));
                }
            }
            inputs[target].audio_from = from;
            if from.is_some() {
                inputs[target].layers_audio = false;
            }
            from
        };
        self.inner.mixer.set_audio_link(id, from);
        // O som das camadas segue o vínculo (câmera com microfone).
        self.inner.refresh_layer_audio();
        Ok(())
    }

    /// Título: leva ao ar (ou não) o som das entradas que aparecem nas camadas
    /// Entrada do modelo — câmeras lado a lado com o som delas, VT num canto
    /// com o áudio do VT. Cada som sai no canal da própria entrada (volume,
    /// mudo e medidor dela), uma vez só, enquanto o título estiver no ar.
    /// Liga no lugar do "áudio de outra entrada" (são uma escolha só).
    pub fn set_layers_audio(&self, id: InputId, on: bool) -> EngineResult<()> {
        let linked = {
            let mut inputs = self.inner.inputs.write();
            let entry = inputs
                .iter_mut()
                .find(|e| e.input.id() == id)
                .ok_or(EngineError::InputNotFound(id))?;
            if !matches!(entry.input, Source::Title(_)) {
                return Err(EngineError::InvalidCapture(
                    "só títulos têm som das camadas Entrada".into(),
                ));
            }
            entry.layers_audio = on;
            on && entry.audio_from.is_some()
        };
        if linked {
            self.set_audio_source(id, None)?;
        }
        if !on {
            self.inner.mixer.set_audio_carry(id, Vec::new());
        }
        self.inner.refresh_layer_audio();
        Ok(())
    }

    /// Fecha e remove uma entrada. Recusa (com o aviso) se ela estiver numa
    /// camada de overlay travada.
    pub fn remove_input(&self, id: InputId) -> EngineResult<()> {
        self.check_input_unlocked(id)?;
        self.remove_input_now(id);
        Ok(())
    }

    /// Remove sem olhar a trava (abrir preset, entrada que falhou ao abrir).
    pub(crate) fn remove_input_now(&self, id: InputId) {
        // Quem usava o áudio desta entrada volta ao próprio; e se ela usava o
        // áudio de outra, a outra volta a soar sozinha.
        let users: Vec<InputId> = self
            .inner
            .inputs
            .read()
            .iter()
            .filter(|e| e.audio_from == Some(id))
            .map(|e| e.input.id())
            .collect();
        for user in users {
            let _ = self.set_audio_source(user, None);
        }
        // MultiCorder dessa entrada para; itens dela saem da PlayList.
        let isos: Vec<IsoRecording> = {
            let mut mc = self.inner.multicorder.lock();
            let (gone, keep): (Vec<_>, Vec<_>) = mc.drain(..).partition(|r| r.input == Some(id));
            *mc = keep;
            gone
        };
        self.inner.finish_recordings(
            isos.into_iter().map(|r| r.active).collect(),
            RecordingOrigin::MultiCorder,
        );
        {
            let mut pl = self.inner.playlist.lock();
            let current_input = pl
                .current
                .and_then(|c| pl.playing().items.get(c))
                .map(|i| i.input);
            for list in &mut pl.lists {
                list.items.retain(|i| i.input != id);
            }
            let playing = pl.playing().items.clone();
            pl.current = current_input
                .filter(|c| *c != id)
                .and_then(|c| playing.iter().position(|i| i.input == c));
        }
        self.inner.mixer.remove_source(id);
        let removed = {
            let mut inputs = self.inner.inputs.write();
            inputs
                .iter()
                .position(|e| e.input.id() == id)
                .map(|i| inputs.remove(i))
        };
        // O pipeline é liberado fora do lock.
        drop(removed);
        self.inner.refresh_feeds();
    }

    /// Lista de entradas na ordem de exibição.
    pub fn inputs(&self) -> Vec<InputInfo> {
        let inputs = self.inner.inputs.read();
        inputs
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut info = e.input.info(i + 1);
                if let Some(from) = e.audio_from {
                    info.audio_from = Some(from);
                    info.has_audio = true;
                }
                info.audio_users = inputs
                    .iter()
                    .filter(|u| u.audio_from == Some(info.id))
                    .map(|u| u.input.id())
                    .collect();
                info.layers_audio = e.layers_audio;
                info.collapsed = e.collapsed;
                info.category = e.category;
                info.click = e.click;
                info
            })
            .collect()
    }

    /// Recolhe (ou abre) a caixa da entrada na lista.
    pub fn set_input_collapsed(&self, id: InputId, collapsed: bool) {
        if let Some(e) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
        {
            e.collapsed = collapsed;
        }
    }

    /// Nomes das categorias de entradas (sem copiar as configurações inteiras).
    pub fn categories(&self) -> sintonia_core::category::CategorySettings {
        self.inner.settings.read().categories.clone()
    }

    /// Põe a entrada numa categoria (0–5: vermelho, verde, laranja, roxo, ciano,
    /// azul) ou tira (`None`). Uma categoria inexistente vira `None`.
    pub fn set_input_category(&self, id: InputId, category: Option<u8>) {
        if let Some(e) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
        {
            e.category = sintonia_core::category::valid_category(category);
        }
    }

    /// Escolhe o que o clique na caixa da entrada faz (Preview, Cut, efeito…).
    pub fn set_input_click(&self, id: InputId, click: ClickAction) {
        if let Some(e) = self
            .inner
            .inputs
            .write()
            .iter_mut()
            .find(|e| e.input.id() == id)
        {
            e.click = match click {
                ClickAction::Efeito(t) => ClickAction::Efeito(TransitionConfig::new(
                    t.kind,
                    t.duration_ms.min(MAX_CLICK_MS),
                )),
                ClickAction::Overlay(n) => ClickAction::Overlay(n.clamp(1, OVERLAY_CHANNELS as u8)),
                other => other,
            };
        }
    }

    /// Clique na caixa da entrada: faz o que estiver escolhido nas
    /// configurações dela (por padrão, põe no Preview). Erro só no overlay
    /// (camada travada).
    pub fn click_input(&self, id: InputId) -> EngineResult<()> {
        let click = self
            .inner
            .inputs
            .read()
            .iter()
            .find(|e| e.input.id() == id)
            .map(|e| e.click);
        match click {
            None => {}
            Some(ClickAction::Preview) => self.set_preview(Some(id)),
            Some(ClickAction::Cut) => self.cut_input(id),
            Some(ClickAction::QuickPlay) => self.quick_play_input(id),
            Some(ClickAction::Efeito(config)) => self.inner.mixer.transition_input(id, config),
            Some(ClickAction::Overlay(n)) => {
                return self.overlay_toggle_input(usize::from(n.max(1)) - 1, id);
            }
        }
        Ok(())
    }

    /// Move a entrada `id` para a posição `to` (0 = a primeira): ela fica com
    /// aquele número e as outras andam uma casa (arrastar uma caixa sobre outra).
    pub fn move_input(&self, id: InputId, to: usize) {
        let mut inputs = self.inner.inputs.write();
        let Some(from) = inputs.iter().position(|e| e.input.id() == id) else {
            return;
        };
        let entry = inputs.remove(from);
        let to = to.min(inputs.len());
        inputs.insert(to, entry);
        drop(inputs);
        self.inner.refresh_feeds();
    }

    /// Id da entrada número `number` (1 = primeira).
    pub fn input_by_number(&self, number: usize) -> Option<InputId> {
        let inputs = self.inner.inputs.read();
        number
            .checked_sub(1)
            .and_then(|i| inputs.get(i))
            .map(|e| e.input.id())
    }

    /// Miniatura de uma entrada (com número de sequência).
    pub fn input_thumbnail(&self, id: InputId) -> Option<(u64, Arc<VideoFrame>)> {
        self.with_input(id, Source::thumbnail).ok().flatten()
    }

    /// Quadro atual de uma entrada em tamanho cheio (janela de monitor da entrada).
    pub fn input_frame(&self, id: InputId) -> Option<(u64, Arc<VideoFrame>)> {
        self.with_input(id, |s| s.source_handle().video.latest_with_seq())
            .ok()
            .flatten()
    }

    /// O navegador embutido está instalado (a aba Navegador pode abrir páginas).
    pub fn browser_available(&self) -> bool {
        sintonia_media::browser::available()
    }

    /// Entrada Navegador: endereço, mouse, teclado, voltar/recarregar… Não
    /// bloqueia (o comando vai para o processo do Chromium).
    pub fn browser_command(
        &self,
        id: InputId,
        comando: sintonia_core::navegador::Comando,
    ) -> EngineResult<()> {
        let enviado = self.with_input(id, |s| match s {
            Source::Live(l) => l.browser_send(comando),
            _ => false,
        })?;
        if enviado {
            Ok(())
        } else {
            Err(EngineError::InvalidCapture(
                "esta entrada não é um Navegador".into(),
            ))
        }
    }

    /// Entrada Navegador: endereço, título, carregando (`None` se não for).
    pub fn browser_state(&self, id: InputId) -> Option<sintonia_core::navegador::EstadoNavegador> {
        self.with_input(id, |s| match s {
            Source::Live(l) => l.browser_state(),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// O que está chegando numa entrada ao vivo ("1920×1080 · 30 fps · MJPEG").
    pub fn input_signal(&self, id: InputId) -> Option<String> {
        self.with_input(id, |s| match s {
            Source::Live(l) => l.signal(),
            _ => None,
        })
        .ok()
        .flatten()
    }

    /// Câmera: os modos que ela oferece, a escolha atual e o modo em uso.
    /// `None` se a entrada não for uma câmera.
    pub fn camera_format(&self, id: InputId) -> Option<CameraFormatInfo> {
        let (key, setting, mode) = {
            let inputs = self.inner.inputs.read();
            let entry = inputs.iter().find(|e| e.input.id() == id)?;
            let Source::Live(live) = &entry.input else {
                return None;
            };
            let PresetSource::AoVivo {
                video: Some(PresetVideo::Dispositivo { key, captura, .. }),
                ..
            } = &entry.origin
            else {
                return None;
            };
            if live.kind() != InputKind::Camera {
                return None;
            }
            (key.clone(), *captura, live.camera_mode())
        };
        let modes = self
            .inner
            .device_handles
            .lock()
            .get(&key)
            .map(|(d, _)| d.modes.clone())
            .unwrap_or_default();
        Some(CameraFormatInfo {
            modes,
            setting,
            mode,
        })
    }

    /// Câmera: troca tamanho, fps e formato com a entrada aberta (ela reabre
    /// em seguida, alguns instantes sem imagem). Devolve o modo escolhido.
    /// Não bloqueia.
    pub fn set_camera_format(
        &self,
        id: InputId,
        setting: CameraSetting,
    ) -> EngineResult<Option<CameraMode>> {
        let info = self
            .camera_format(id)
            .ok_or_else(|| EngineError::InvalidCapture("esta entrada não é uma câmera".into()))?;
        let mode = sintonia_core::camera::resolve(&info.modes, &setting, &self.inner.format);
        if mode.is_none() && !setting.is_auto() && !info.modes.is_empty() {
            return Err(EngineError::InvalidCapture(format!(
                "a câmera não oferece {}",
                setting.label()
            )));
        }
        let mut inputs = self.inner.inputs.write();
        let entry = inputs
            .iter_mut()
            .find(|e| e.input.id() == id)
            .ok_or(EngineError::InputNotFound(id))?;
        let Source::Live(live) = &entry.input else {
            return Err(EngineError::InvalidCapture(
                "esta entrada não é uma câmera".into(),
            ));
        };
        live.set_camera_mode(mode);
        let title = live.title().to_owned();
        if let PresetSource::AoVivo {
            video: Some(PresetVideo::Dispositivo { captura, .. }),
            ..
        } = &mut entry.origin
        {
            *captura = setting;
        }
        tracing::info!(
            entrada = %title,
            pedido = %setting.label(),
            modo = %mode.map_or_else(|| "o do sistema".to_owned(), |m| m.label()),
            "formato da câmera trocado"
        );
        Ok(mode)
    }

    /// Entrada NDI: a qualidade da recepção (`None` se não for NDI).
    pub fn ndi_quality(&self, id: InputId) -> Option<NdiQuality> {
        let inputs = self.inner.inputs.read();
        match &inputs.iter().find(|e| e.input.id() == id)?.input {
            Source::Live(live) => live.ndi_quality(),
            _ => None,
        }
    }

    /// Entrada NDI: troca a qualidade da recepção com a entrada aberta (ela
    /// reconecta em seguida, alguns instantes sem imagem). Não bloqueia.
    pub fn set_ndi_quality(&self, id: InputId, quality: NdiQuality) -> EngineResult<()> {
        let mut inputs = self.inner.inputs.write();
        let entry = inputs
            .iter_mut()
            .find(|e| e.input.id() == id)
            .ok_or(EngineError::InputNotFound(id))?;
        let Source::Live(live) = &entry.input else {
            return Err(EngineError::InvalidCapture("esta entrada não é NDI".into()));
        };
        if !live.set_ndi_quality(quality) {
            return Err(EngineError::InvalidCapture("esta entrada não é NDI".into()));
        }
        let title = live.title().to_owned();
        match &mut entry.origin {
            PresetSource::AoVivo {
                video: Some(PresetVideo::Dispositivo { qualidade_ndi, .. }),
                ..
            } => *qualidade_ndi = quality,
            PresetSource::AoVivo {
                video: Some(PresetVideo::Ndi { qualidade, .. }),
                ..
            } => *qualidade = quality,
            _ => {}
        }
        tracing::info!(entrada = %title, qualidade = ?quality, "qualidade do NDI trocada");
        Ok(())
    }

    fn with_input<R>(&self, id: InputId, f: impl FnOnce(&Source) -> R) -> EngineResult<R> {
        let inputs = self.inner.inputs.read();
        inputs
            .iter()
            .find(|e| e.input.id() == id)
            .map(|e| f(&e.input))
            .ok_or(EngineError::InputNotFound(id))
    }

    pub fn play(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, Source::play)
    }

    pub fn pause(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, Source::pause)
    }

    pub fn toggle_play(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, Source::toggle_play)
    }

    pub fn restart(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, Source::restart)
    }

    pub fn seek(&self, id: InputId, position: Duration) -> EngineResult<()> {
        self.with_input(id, |i| i.seek(position))
    }

    pub fn set_looping(&self, id: InputId, looping: bool) -> EngineResult<()> {
        self.with_input(id, |i| i.set_looping(looping))
    }

    /// Trecho que toca de um vídeo/áudio (Mark In / Mark Out, como no vMix):
    /// começa no Mark In e termina — ou volta, no loop — no Mark Out.
    /// `None` tira a marca.
    pub fn set_marks(
        &self,
        id: InputId,
        mark_in: Option<Duration>,
        mark_out: Option<Duration>,
    ) -> EngineResult<()> {
        self.with_input(id, |i| i.set_marks(mark_in, mark_out))
    }

    /// Configurações da entrada (cor, chroma/luma key, posição) em uso.
    pub fn input_look(&self, id: InputId) -> EngineResult<InputLook> {
        self.with_input(id, Source::look)
    }

    /// Muda as configurações da entrada. Valem em tudo que mostra a entrada:
    /// Preview, Output, camadas de overlay, miniatura e MultiCorder.
    pub fn set_input_look(&self, id: InputId, look: InputLook) -> EngineResult<()> {
        if self.with_input(id, |i| i.set_look(look))? {
            Ok(())
        } else {
            Err(EngineError::InvalidCapture(
                "títulos não têm configurações de imagem (ajuste no Composer)".into(),
            ))
        }
    }

    /// Último quadro da entrada sem os ajustes (conta-gotas do chroma key).
    pub fn input_raw_frame(&self, id: InputId) -> Option<Arc<VideoFrame>> {
        self.with_input(id, Source::raw_frame).ok().flatten()
    }

    /// Cor da entrada no ponto (`x`, `y`) em frações do quadro (0–1), média
    /// de um quadradinho em volta — o conta-gotas do chroma key. Usa o quadro
    /// sem ajustes.
    pub fn input_sample_color(&self, id: InputId, x: f32, y: f32) -> Option<[u8; 3]> {
        let frame = self.input_raw_frame(id)?;
        let px = |f: f32, size: u32| (f.clamp(0.0, 1.0) * size as f32) as u32;
        let (w, h) = (frame.width(), frame.height());
        sintonia_mixer::look::sample_color(
            &frame,
            px(x, w).min(w.saturating_sub(1)),
            px(y, h).min(h.saturating_sub(1)),
            (w / 400).max(1),
        )
    }

    /// Cor do fundo para o chroma key (a cor forte mais comum nas bordas).
    pub fn input_auto_key_color(&self, id: InputId) -> Option<[u8; 3]> {
        sintonia_mixer::look::auto_key_color(&*self.input_raw_frame(id)?)
    }

    /// Renomeia uma entrada (o título aparece na lista, nos monitores e no mixer).
    pub fn rename_input(&self, id: InputId, title: &str) -> EngineResult<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(EngineError::InvalidCapture(
                "o nome não pode ficar vazio".into(),
            ));
        }
        let mut inputs = self.inner.inputs.write();
        let entry = inputs
            .iter_mut()
            .find(|e| e.input.id() == id)
            .ok_or(EngineError::InputNotFound(id))?;
        entry.input.set_title(title);
        Ok(())
    }

    pub fn set_volume(&self, id: InputId, volume: f32) -> EngineResult<()> {
        self.with_input(id, |i| {
            i.source_handle()
                .controls
                .volume
                .set(volume.clamp(0.0, 2.0));
        })
    }

    /// Ganho de entrada em dB (0 a 24), antes do volume — microfone fraco.
    pub fn set_audio_gain_db(&self, id: InputId, db: f32) -> EngineResult<()> {
        self.with_input(id, |i| i.source_handle().controls.set_gain_db(db))
    }

    /// Como os canais chegam: esquerdo nos dois lados, direito nos dois,
    /// mono, inverter (aba Áudio da entrada).
    pub fn set_channel_mode(
        &self,
        id: InputId,
        mode: sintonia_core::audio::ChannelMode,
    ) -> EngineResult<()> {
        self.with_input(id, |i| i.source_handle().controls.set_channel_mode(mode))
    }

    pub fn set_muted(&self, id: InputId, muted: bool) -> EngineResult<()> {
        self.with_input(id, |i| i.source_handle().controls.set_muted(muted))
    }

    pub fn set_audio_follow_video(&self, id: InputId, follow: bool) -> EngineResult<()> {
        self.with_input(id, |i| i.source_handle().controls.set_follow_video(follow))
    }

    // ------------------------------------------------------------ mixer

    pub fn set_preview(&self, id: Option<InputId>) {
        self.inner.mixer.set_preview(id);
    }

    /// Corte seco Preview → Program.
    pub fn cut(&self) {
        self.inner.mixer.cut();
    }

    /// "Quick Play": transição padrão Preview → Program.
    pub fn quick_play(&self) {
        let config = self.inner.settings.read().quick_play;
        self.inner.mixer.transition(config);
    }

    /// Dispara um dos 4 botões de transição (índice 0..=3).
    pub fn transition_slot(&self, slot: usize) {
        let config = self.inner.settings.read().transitions.get(slot).copied();
        if let Some(config) = config {
            self.inner.mixer.transition(config);
        }
    }

    pub fn transition(&self, config: TransitionConfig) {
        self.inner.mixer.transition(config);
    }

    /// Posição da T-bar (usa o efeito do botão de transição 1).
    pub fn set_tbar(&self, position: f32) {
        let kind = self.inner.settings.read().transitions[0].kind;
        self.inner.mixer.set_tbar(position, kind);
    }

    /// Botão "Cut" de uma entrada: vai direto para o Program.
    pub fn cut_input(&self, id: InputId) {
        self.inner.mixer.cut_input(id);
    }

    /// Botão "Quick Play" de uma entrada.
    pub fn quick_play_input(&self, id: InputId) {
        let config = self.inner.settings.read().quick_play;
        self.inner.mixer.transition_input(id, config);
    }

    /// Liga/desliga o Fade To Black.
    pub fn toggle_fade_to_black(&self) {
        let ms = self.inner.settings.read().ftb_duration_ms;
        self.inner
            .mixer
            .toggle_fade_to_black(Duration::from_millis(u64::from(ms)));
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.inner.mixer.set_master_volume(volume);
    }

    pub fn mixer_status(&self) -> MixerStatus {
        let mut status = self.inner.mixer.status();
        let channels = self.inner.settings.read().overlays.channels;
        for (o, c) in status.overlays.iter_mut().zip(channels) {
            o.locked = c.locked;
        }
        status
    }

    pub fn preview_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.inner.mixer.preview_frame()
    }

    pub fn program_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.inner.mixer.program_frame()
    }

    /// Silencia/libera o master.
    pub fn set_master_muted(&self, muted: bool) {
        self.inner.mixer.set_master_muted(muted);
    }

    /// Zera a medição integrada de loudness (LUFS I, LRA e pico real).
    pub fn reset_loudness(&self) {
        self.inner.mixer.reset_loudness();
    }

    // ------------------------------------------------------------ monitor de áudio

    /// Dispositivos de saída de áudio do computador, da última busca (não
    /// bloqueia: serve para a interface). Pede uma busca nova em segundo plano,
    /// para a próxima vez já mostrar o que foi plugado depois.
    pub fn audio_output_devices(&self) -> Vec<String> {
        let spawned = thread::Builder::new()
            .name("sintonia-saidas-audio".into())
            .spawn(|| {
                sintonia_output::probe_audio_outputs();
            });
        if let Err(e) = spawned {
            tracing::warn!("não foi possível procurar as saídas de áudio: {e}");
        }
        sintonia_output::audio_output_devices()
    }

    /// Liga/desliga a saída de áudio no PC (salva nas configurações).
    pub fn set_monitor_enabled(&self, enabled: bool) -> EngineResult<()> {
        self.update_settings(|s| s.audio.monitor.enabled = enabled)
    }

    /// Volume do monitor (não afeta transmissão/gravação).
    pub fn set_monitor_volume(&self, volume: f32) -> EngineResult<()> {
        self.update_settings(|s| s.audio.monitor.volume = volume.clamp(0.0, 2.0))
    }

    /// Escolhe o dispositivo de saída (`None` = padrão do sistema).
    pub fn set_monitor_device(&self, device: Option<String>) -> EngineResult<()> {
        self.update_settings(|s| s.audio.monitor.device = device)
    }

    pub fn monitor_info(&self) -> MonitorInfo {
        let settings = self.inner.settings.read().audio.monitor.clone();
        let slot = self.inner.monitor.lock();
        MonitorInfo {
            enabled: settings.enabled,
            device: slot.as_ref().map_or_else(
                || {
                    settings
                        .device
                        .clone()
                        .unwrap_or_else(|| "Padrão do sistema".into())
                },
                |s| s.monitor.device_label().to_owned(),
            ),
            volume: settings.volume,
            error: slot
                .as_ref()
                .and_then(|s| s.monitor.error())
                .or_else(|| self.inner.monitor_error.lock().clone()),
        }
    }

    // ------------------------------------------------------------ stream

    /// Inicia todos os destinos habilitados e configurados (e a gravação, se
    /// "gravar junto com a transmissão" estiver ligado). Destinos que falharem
    /// são reportados, mas não impedem os demais.
    pub fn start_streaming(&self) -> EngineResult<()> {
        let settings = self.inner.settings.read().clone();
        let candidates: Vec<usize> = settings
            .stream
            .destinations
            .iter()
            .enumerate()
            .filter(|(_, d)| d.enabled && d.is_configured())
            .map(|(i, _)| i)
            .collect();
        if candidates.is_empty() {
            return Err(EngineError::NoStreamDestination);
        }
        let mut errors: Vec<String> = candidates
            .into_iter()
            .filter_map(|i| {
                self.start_stream_destination(i).err().map(|e| {
                    let label = settings.stream.destinations[i].label(i);
                    format!("{label}: {e}")
                })
            })
            .collect();
        if settings.recording.start_with_stream
            && !self.is_recording()
            && let Err(e) = self.start_recording()
        {
            errors.push(format!("Gravação: {e}"));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(EngineError::Multiple(errors.join("\n")))
        }
    }

    /// Destino pelo nome dado pelo operador ou "Destino N" (sem diferenciar
    /// maiúsculas e espaços nas pontas).
    pub fn stream_destination_by_name(&self, name: &str) -> Option<usize> {
        let wanted = name.trim().to_lowercase();
        let s = self.inner.settings.read();
        let count = s.stream.destinations.len();
        s.stream
            .destinations
            .iter()
            .enumerate()
            .find(|(i, d)| d.label(*i).trim().to_lowercase() == wanted)
            .map(|(i, _)| i)
            // "Destino 2" continua valendo depois que o destino ganha um nome.
            .or_else(|| {
                sintonia_core::automation::destination_number(&wanted).filter(|i| *i < count)
            })
    }

    /// Nomes de todos os destinos ("YouTube da igreja", "Destino 2"...).
    pub fn stream_destination_labels(&self) -> Vec<String> {
        self.inner
            .settings
            .read()
            .stream
            .destinations
            .iter()
            .enumerate()
            .map(|(i, d)| d.label(i))
            .collect()
    }

    /// Inicia um destino específico (0..STREAM_DESTINATIONS).
    pub fn start_stream_destination(&self, index: usize) -> EngineResult<()> {
        if let Some(slot) = self.inner.streams.lock().get_mut(index) {
            slot.retry = None;
        }
        self.inner.start_stream(index)
    }

    /// Para um destino específico (cancela reconexões pendentes).
    pub fn stop_stream_destination(&self, index: usize) {
        self.inner.stop_stream(index);
    }

    /// Liga/desliga um destino.
    pub fn toggle_stream_destination(&self, index: usize) -> EngineResult<()> {
        let busy = self
            .inner
            .streams
            .lock()
            .get(index)
            .is_some_and(|s| s.active.is_some() || s.retry.is_some());
        if busy {
            self.stop_stream_destination(index);
            Ok(())
        } else {
            self.start_stream_destination(index)
        }
    }

    /// Para todos os destinos.
    pub fn stop_streaming(&self) {
        for i in 0..STREAM_DESTINATIONS {
            self.stop_stream_destination(i);
        }
    }

    /// Verdadeiro se algum destino está ativo (ou reconectando).
    pub fn is_streaming(&self) -> bool {
        self.inner.streams.lock().iter().any(|s| {
            s.retry.is_some()
                || s.active
                    .as_ref()
                    .is_some_and(|a| a.pipeline.state().is_active())
        })
    }

    /// Botão "Transmitir": liga se nada estiver no ar; senão desliga tudo.
    pub fn toggle_streaming(&self) -> EngineResult<()> {
        let any = self
            .inner
            .streams
            .lock()
            .iter()
            .any(|s| s.active.is_some() || s.retry.is_some());
        if any {
            self.stop_streaming();
            Ok(())
        } else {
            self.start_streaming()
        }
    }

    /// Estado de cada destino (sempre `STREAM_DESTINATIONS` itens).
    pub fn stream_infos(&self) -> Vec<OutputInfo> {
        let settings = self.inner.settings.read();
        self.inner
            .streams
            .lock()
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let detail = settings
                    .stream
                    .destinations
                    .get(i)
                    .map(|d| d.display_url())
                    .unwrap_or_default();
                match (&slot.active, &slot.retry) {
                    (Some(a), retry) => {
                        let mut info = a.pipeline.info();
                        if let Some(r) = retry
                            && !matches!(info.state, OutputState::Running { .. })
                        {
                            info.note = Some(format!("reconectando · tentativa {}", r.attempt));
                        }
                        info
                    }
                    (None, Some(r)) => OutputInfo {
                        state: OutputState::Error(r.last_error.clone()),
                        detail,
                        note: Some(format!(
                            "reconectando em {} s · tentativa {}",
                            r.at.saturating_duration_since(Instant::now()).as_secs() + 1,
                            r.attempt
                        )),
                        ..OutputInfo::default()
                    },
                    (None, None) => OutputInfo {
                        detail,
                        ..OutputInfo::default()
                    },
                }
            })
            .collect()
    }

    // ------------------------------------------------------------ gravação

    /// Inicia a gravação e devolve o caminho do arquivo.
    pub fn start_recording(&self) -> EngineResult<PathBuf> {
        self.inner.start_recording()
    }

    /// Para a gravação (o arquivo é finalizado em segundo plano).
    pub fn stop_recording(&self) {
        let active = self.inner.recording.lock().take();
        let vertical = self.inner.recording_vertical.lock().take();
        self.inner.finish_recordings(
            active.into_iter().chain(vertical).collect(),
            RecordingOrigin::Gravacao,
        );
        self.inner.disk.lock().low = None;
    }

    pub fn is_recording(&self) -> bool {
        self.inner
            .recording
            .lock()
            .as_ref()
            .is_some_and(|a| a.pipeline.state().is_active())
    }

    /// Botão "Gravar".
    pub fn toggle_recording(&self) -> EngineResult<()> {
        let any = self.inner.recording.lock().is_some();
        if any {
            self.stop_recording();
            Ok(())
        } else {
            self.start_recording().map(|_| ())
        }
    }

    pub fn recording_info(&self) -> OutputInfo {
        self.inner
            .recording
            .lock()
            .as_ref()
            .map(|a| a.pipeline.info())
            .unwrap_or_else(|| OutputInfo {
                detail: self
                    .inner
                    .settings
                    .read()
                    .recording
                    .directory
                    .display()
                    .to_string(),
                ..OutputInfo::default()
            })
    }

    /// Espaço livre no disco da pasta de gravação.
    pub fn recording_free_space(&self) -> Option<u64> {
        let dir = self.inner.settings.read().recording.directory.clone();
        free_space(&dir)
    }

    // ------------------------------------------------------------ ciclo de vida

    /// Para todas as saídas (aguardando a finalização dos arquivos) e fecha as entradas.
    pub fn shutdown(&self) {
        self.stop_streaming();
        self.stop_recording();
        self.stop_multicorder();
        self.stop_external();
        let mut vertical = self.vertical();
        vertical.enabled = false;
        let _ = self.inner.apply_vertical(&vertical);
        if let Some(slot) = self.inner.monitor.lock().take() {
            self.inner.mixer.remove_sink(slot.sink);
        }
        let pending: Vec<_> = self.inner.finishing.lock().drain(..).collect();
        for h in pending {
            let _ = h.join();
        }
        self.inner.inputs.write().clear();
        self.inner.overlays.feeds.set(Vec::new());
        self.inner.stop.store(true, Ordering::Release);
        self.inner.devices.lock().take();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Só quem criou a engine desliga tudo; as cópias internas usadas por
        // threads de segundo plano (`Engine::handle`) não têm a thread de eventos.
        if let Some(t) = self.event_thread.take() {
            self.shutdown();
            let _ = t.join();
        }
    }
}

/// Mensagem que o operador entende para falhas da saída externa.
fn external_error(kind: ExternalKind, label: &str, raw: &str) -> String {
    let lower = raw.to_lowercase();
    match kind {
        ExternalKind::Ndi(_) if lower.contains("ndisink") && lower.contains("ausente") => {
            "NDI indisponível: instale o NDI Tools (ou o NDI Runtime) e abra o Sintonia de novo"
                .into()
        }
        ExternalKind::Ndi(_) if lower.contains("ndi") && !lower.contains("nome") => {
            format!("{label}: o NDI não abriu (o NDI Tools/Runtime está instalado?) — {raw}")
        }
        ExternalKind::Ndi(_) => format!("{label}: {raw}"),
        ExternalKind::Sdi(_) if lower.contains("decklink") && lower.contains("ausente") => {
            "SDI indisponível: instale o Blackmagic Desktop Video".into()
        }
        ExternalKind::Sdi(_) if lower.contains("formato") => format!("{label}: {raw}"),
        ExternalKind::Sdi(_) => format!(
            "{label}: a placa Blackmagic não abriu (está conectada, com o Desktop Video, o \
             conector está como saída e aceita este formato?) — {raw}"
        ),
    }
}

/// Uma saída da Externa a ligar.
struct ExternalJob {
    kind: ExternalKind,
    label: String,
    target: OutputTarget,
    feed: ExternalFeed,
}

/// Uma saída da Externa pelo nome (sem diferença de maiúsculas): NDI
/// primeiro, depois SDI.
fn external_kind_by_name(
    ext: &sintonia_core::settings::ExternalSettings,
    name: &str,
) -> EngineResult<ExternalKind> {
    let wanted = name.trim().to_lowercase();
    ext.ndi
        .iter()
        .position(|o| o.title().to_lowercase() == wanted)
        .map(ExternalKind::Ndi)
        .or_else(|| {
            ext.sdi
                .iter()
                .position(|o| o.title().to_lowercase() == wanted)
                .map(ExternalKind::Sdi)
        })
        .ok_or_else(|| {
            EngineError::Multiple(format!(
                "não há saída externa chamada \"{}\" (veja a engrenagem ao lado de Externa)",
                name.trim()
            ))
        })
}

/// As duas saídas não podem estar no ar juntas: mesmo nome NDI na rede ou
/// mesmo conector SDI.
fn external_clash(
    ext: &sintonia_core::settings::ExternalSettings,
    a: ExternalKind,
    b: ExternalKind,
) -> bool {
    match (a, b) {
        (ExternalKind::Ndi(a), ExternalKind::Ndi(b)) if a != b => ext
            .ndi
            .get(a)
            .zip(ext.ndi.get(b))
            .is_some_and(|(x, y)| x.same_name(y)),
        (ExternalKind::Sdi(a), ExternalKind::Sdi(b)) if a != b => ext
            .sdi
            .get(a)
            .zip(ext.sdi.get(b))
            .is_some_and(|(x, y)| x.same_connector(y)),
        _ => false,
    }
}

/// Começo do nome da saída no botão ("NDI · Retorno"), para achar as falhas dela.
fn external_prefix(ext: &sintonia_core::settings::ExternalSettings, kind: ExternalKind) -> String {
    match kind {
        ExternalKind::Ndi(i) => format!(
            "NDI · {}",
            ext.ndi.get(i).map(|o| o.title()).unwrap_or_default()
        ),
        ExternalKind::Sdi(i) => format!(
            "SDI · {}",
            ext.sdi.get(i).map(|o| o.title()).unwrap_or_default()
        ),
    }
}

/// O que alimenta uma saída da Externa.
enum ExternalFeed {
    /// O Program, com estas camadas de overlay.
    Program(u8),
    /// Uma entrada crua.
    Input(InputId),
}

/// Conector de uma saída SDI: o `persistent-id` salvo, se a placa ainda o
/// tem; senão o da placa de mesmo nome (o id muda de um computador para
/// outro); senão o número da saída.
fn sdi_port(
    out: &sintonia_core::sdi::SdiOutput,
    found: Option<&[sintonia_core::sdi::SdiDevice]>,
) -> (u32, Option<i64>) {
    let saved = (out.persistent_id >= 0).then_some(out.persistent_id);
    let Some(found) = found.filter(|f| !f.is_empty()) else {
        return (out.device, saved);
    };
    if let Some(d) = found
        .iter()
        .find(|d| saved.is_some() && d.persistent_id == saved)
        .or_else(|| {
            found
                .iter()
                .find(|d| !out.device_name.is_empty() && d.name == out.device_name)
        })
    {
        return (d.number, d.persistent_id);
    }
    (out.device, None)
}

/// Nome de arquivo seguro a partir do nome de uma entrada.
fn safe_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        "Entrada".into()
    } else {
        cleaned
    }
}

/// Nome curto de um stream para o título da entrada ("SRT 192.168.0.10:9000").
fn stream_label(url: &str) -> String {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    // Sem usuário e senha (`srt://usuario:senha@servidor`).
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = if host.is_empty() || host.starts_with(':') {
        format!("porta {}", host.trim_start_matches(':'))
    } else {
        host.to_owned()
    };
    // Só protocolo e servidor: o caminho pode ter a chave do stream.
    format!("{} · {host}", scheme.to_ascii_uppercase())
}

/// Nome da entrada Navegador: só o site ("youtube.com", sem "www." nem o
/// caminho, que pode ter tokens de painéis e gráficos); "Navegador" para
/// página em branco, `data:` e arquivo local.
pub fn browser_label(url: &str) -> String {
    let host = sintonia_media::browser::url_host(url);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() || host.starts_with("about:") || host.starts_with("data:") {
        "Navegador".to_owned()
    } else {
        host.to_owned()
    }
}

/// Espaço livre no disco de `dir` (ou da pasta existente mais próxima).
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut p = Some(dir);
    while let Some(d) = p {
        if d.exists() {
            return fs4::available_space(d).ok();
        }
        p = d.parent();
    }
    None
}

/// Nome único para a gravação a partir do modelo das configurações.
fn recording_path(rec: &sintonia_core::settings::RecordingSettings) -> PathBuf {
    let now = chrono::Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let time = now.format("%H-%M-%S").to_string();
    let ext = rec.container.extension();
    let uses_counter = rec.file_name_template.contains("{contador}");
    for counter in 1..10_000u32 {
        let name = rec.render_file_name(&date, &time, counter);
        let path = rec.directory.join(format!("{name}.{ext}"));
        if !path.exists() {
            return path;
        }
        if !uses_counter {
            // Mesmo segundo: acrescenta (2), (3)...
            let path = rec
                .directory
                .join(format!("{name} ({}).{ext}", counter + 1));
            if !path.exists() {
                return path;
            }
        }
    }
    rec.directory.join(format!("Sintonia {date} {time}.{ext}"))
}

impl Inner {
    /// Publica o vídeo de cada entrada, pelo número, para as camadas Entrada
    /// dos modelos do Composer. Títulos ficam de fora (título dentro de título
    /// viraria um espelho infinito). Nunca chamar com o lock das entradas
    /// preso para escrita.
    fn refresh_feeds(&self) {
        let slots = self
            .inputs
            .read()
            .iter()
            .map(|e| match e.input {
                Source::Title(_) => None,
                _ => Some(e.input.source_handle().video),
            })
            .collect();
        self.overlays.feeds.set(slots);
        self.refresh_layer_audio();
    }

    /// Diz ao mixer quais sons cada título com "som das camadas" leva ao ar:
    /// o das entradas das camadas Entrada visíveis (pelo número), ou o áudio
    /// que cada uma usa (câmera + microfone). Acompanha as mudanças de modelo,
    /// de ordem e de vínculo porque roda junto com `refresh_feeds`.
    fn refresh_layer_audio(&self) {
        let carries: Vec<(InputId, Vec<InputId>)> = {
            let inputs = self.inputs.read();
            inputs
                .iter()
                .filter(|e| e.layers_audio)
                .filter_map(|e| match &e.input {
                    Source::Title(t) => Some((t.id(), t.input().model())),
                    _ => None,
                })
                .map(|(id, model)| {
                    let mut ids = Vec::new();
                    for layer in model
                        .layers
                        .iter()
                        .filter(|l| l.kind == LayerKind::Input && l.visible)
                    {
                        let Some(other) = usize::try_from(layer.input)
                            .ok()
                            .and_then(|n| n.checked_sub(1))
                            .and_then(|i| inputs.get(i))
                        else {
                            continue;
                        };
                        if matches!(other.input, Source::Title(_)) {
                            continue;
                        }
                        let sound = other.audio_from.unwrap_or_else(|| other.input.id());
                        if !ids.contains(&sound) {
                            ids.push(sound);
                        }
                    }
                    (id, ids)
                })
                .collect()
        };
        for (id, ids) in carries {
            self.mixer.set_audio_carry(id, ids);
        }
    }

    fn finish_in_background(&self, active: ActiveOutput) {
        self.finish_then(active, |_| {});
    }

    /// Finaliza gravações em segundo plano e, quando todos os arquivos estiverem
    /// fechados no disco, avisa a automação ("Gravação terminou").
    fn finish_recordings(&self, actives: Vec<ActiveOutput>, origin: RecordingOrigin) {
        if actives.is_empty() {
            return;
        }
        let batch = self.finished.lock().begin(origin, actives.len());
        for active in actives {
            let finished = Arc::clone(&self.finished);
            self.finish_then(active, move |pipeline| {
                let files = pipeline.output_files();
                finished.lock().file_done(batch, files);
            });
        }
    }

    /// Desliga a saída de onde ela recebe os quadros.
    fn detach(&self, sink: SinkRef) {
        match sink {
            SinkRef::Mixer(id) => self.mixer.remove_sink(id),
            SinkRef::Vertical(id) => {
                if let Some(bus) = self.vertical.lock().as_ref() {
                    bus.detach(id);
                }
            }
        }
    }

    /// Para a saída numa thread própria e depois chama `after` (lá mesmo).
    fn finish_then(
        &self,
        active: ActiveOutput,
        after: impl FnOnce(&OutputPipeline) + Send + 'static,
    ) {
        self.detach(active.sink);
        let mut pipeline = active.pipeline;
        let handle = thread::Builder::new()
            .name("output-finish".into())
            .spawn(move || {
                pipeline.stop(OUTPUT_STOP_TIMEOUT);
                after(&pipeline);
            });
        match handle {
            Ok(h) => {
                let mut finishing = self.finishing.lock();
                finishing.retain(|h| !h.is_finished());
                finishing.push(h);
            }
            Err(e) => tracing::error!("não foi possível finalizar a saída em segundo plano: {e}"),
        }
    }

    fn start_stream(&self, index: usize) -> EngineResult<()> {
        let dest = self
            .settings
            .read()
            .stream
            .destinations
            .get(index)
            .cloned()
            .ok_or(EngineError::NoStreamDestination)?;
        if !dest.is_configured() {
            return Err(EngineError::NoStreamDestination);
        }
        if self.streams.lock().get(index).is_some_and(|s| {
            s.active
                .as_ref()
                .is_some_and(|a| a.pipeline.state().is_active())
        }) {
            return Ok(());
        }
        let target = match dest.protocol {
            StreamProtocol::Rtmp => OutputTarget::Rtmp {
                url: dest.full_url(),
            },
            StreamProtocol::Srt => OutputTarget::Srt {
                uri: dest.full_url(),
            },
        };
        let detail = dest.display_url();
        let vertical = dest.format.is_vertical();
        if vertical {
            self.ensure_vertical()?;
        }
        let pipeline = OutputPipeline::start(&OutputConfig {
            target,
            encoder: dest.encoder,
            format: if vertical {
                self.vertical_format()
            } else {
                self.format
            },
            detail,
        })?;
        let sink = if vertical {
            self.attach_vertical(pipeline.feeder())?
        } else {
            SinkRef::Mixer(self.mixer.add_sink(pipeline.feeder()))
        };
        let previous = self
            .streams
            .lock()
            .get_mut(index)
            .and_then(|slot| slot.active.replace(ActiveOutput { pipeline, sink }));
        if let Some(old) = previous {
            self.finish_in_background(old);
        }
        Ok(())
    }

    fn stop_stream(&self, index: usize) {
        let active = self.streams.lock().get_mut(index).and_then(|slot| {
            slot.retry = None;
            slot.active.take()
        });
        if let Some(active) = active {
            self.finish_in_background(active);
        }
    }

    fn start_recording(&self) -> EngineResult<PathBuf> {
        let mut recording = self.recording.lock();
        if let Some(active) = recording.as_ref()
            && active.pipeline.state().is_active()
        {
            return Ok(PathBuf::from(active.pipeline.info().detail));
        }
        let rec = self.settings.read().recording.clone();
        std::fs::create_dir_all(&rec.directory).map_err(|source| EngineError::RecordingDir {
            path: rec.directory.clone(),
            source,
        })?;
        let path = recording_path(&rec);
        let overlay_mask = rec.overlay_mask();
        let split = rec
            .split_enabled
            .then(|| Duration::from_secs(u64::from(rec.split_minutes.max(1)) * 60));
        let pipeline = OutputPipeline::start(&OutputConfig {
            target: OutputTarget::File {
                path: path.clone(),
                container: rec.container,
                split,
            },
            encoder: rec.encoder.clone(),
            format: self.format,
            detail: path.display().to_string(),
        })?;
        let sink = SinkRef::Mixer(
            self.mixer
                .add_sink_with_overlays(pipeline.feeder(), overlay_mask),
        );
        let previous = recording.replace(ActiveOutput { pipeline, sink });
        drop(recording);
        // Vertical junto: "… vertical.mp4" (uma falha aqui não para a gravação).
        let vertical = self.settings.read().vertical.clone();
        let previous_vertical = if vertical.enabled && vertical.record {
            match self.start_vertical_recording(&path, &rec, split) {
                Ok(active) => self.recording_vertical.lock().replace(active),
                Err(e) => {
                    tracing::warn!("gravação vertical não começou: {e}");
                    self.recording_vertical.lock().take()
                }
            }
        } else {
            self.recording_vertical.lock().take()
        };
        self.finish_recordings(
            previous.into_iter().chain(previous_vertical).collect(),
            RecordingOrigin::Gravacao,
        );
        *self.disk.lock() = DiskState::default();
        tracing::info!(path = %path.display(), "gravação iniciada");
        Ok(path)
    }

    /// Gravação da vertical ao lado de `path`.
    fn start_vertical_recording(
        &self,
        path: &Path,
        rec: &sintonia_core::settings::RecordingSettings,
        split: Option<Duration>,
    ) -> EngineResult<ActiveOutput> {
        let vpath = Inner::vertical_path(path);
        let pipeline = OutputPipeline::start(&OutputConfig {
            target: OutputTarget::File {
                path: vpath.clone(),
                container: rec.container,
                split,
            },
            encoder: rec.encoder.clone(),
            format: self.vertical_format(),
            detail: vpath.display().to_string(),
        })?;
        let sink = self.attach_vertical(pipeline.feeder())?;
        tracing::info!(path = %vpath.display(), "gravação vertical iniciada");
        Ok(ActiveOutput { pipeline, sink })
    }

    /// (Re)abre a saída de áudio do PC conforme as configurações.
    fn restart_monitor(&self) {
        if let Some(old) = self.monitor.lock().take() {
            self.mixer.remove_sink(old.sink);
        }
        *self.monitor_error.lock() = None;
        let cfg = self.settings.read().audio.monitor.clone();
        if !cfg.enabled {
            return;
        }
        match AudioMonitor::start(cfg.device.as_deref(), cfg.volume) {
            Ok(monitor) => {
                let sink = self.mixer.add_sink(monitor.feeder());
                *self.monitor.lock() = Some(MonitorSlot { monitor, sink });
            }
            Err(e) => {
                tracing::warn!("sem saída de áudio no PC: {e}");
                *self.monitor_error.lock() = Some(e.to_string());
            }
        }
    }

    /// Rotina periódica: reconexão automática e espaço em disco.
    fn supervise(&self) {
        self.overlay_tick();
        let settings = self.settings.read().clone();
        let now = Instant::now();
        self.cpu.lock().sample(now);
        let mut to_finish = Vec::new();
        let mut to_start = Vec::new();
        {
            let mut streams = self.streams.lock();
            for (i, slot) in streams.iter_mut().enumerate() {
                let auto = settings
                    .stream
                    .destinations
                    .get(i)
                    .is_some_and(|d| d.auto_reconnect);
                if let Some(active) = &slot.active {
                    match active.pipeline.state() {
                        OutputState::Running { .. } => slot.retry = None,
                        OutputState::Error(e) if auto => {
                            let attempt = slot.retry.as_ref().map_or(1, |r| r.attempt + 1);
                            tracing::warn!(destino = i + 1, attempt, "transmissão caiu: {e}");
                            slot.retry = Some(Retry {
                                at: now + reconnect_delay(attempt),
                                attempt,
                                last_error: e,
                            });
                            if let Some(old) = slot.active.take() {
                                to_finish.push(old);
                            }
                        }
                        _ => {}
                    }
                }
                if slot.active.is_none() && slot.retry.as_ref().is_some_and(|r| r.at <= now) {
                    to_start.push(i);
                }
            }
        }
        for old in to_finish {
            self.finish_in_background(old);
        }
        for i in to_start {
            tracing::info!(destino = i + 1, "tentando reconectar");
            if let Err(e) = self.start_stream(i)
                && let Some(slot) = self.streams.lock().get_mut(i)
                && let Some(r) = &mut slot.retry
            {
                r.attempt += 1;
                r.at = Instant::now() + reconnect_delay(r.attempt);
                r.last_error = e.to_string();
            }
        }

        // Espaço em disco durante a gravação.
        let recording = self.recording.lock().is_some();
        let mut disk = self.disk.lock();
        if recording
            && settings.recording.warn_low_disk
            && disk.checked.is_none_or(|t| t.elapsed() >= DISK_CHECK_EVERY)
        {
            disk.checked = Some(now);
            disk.low = free_space(&settings.recording.directory).filter(|f| *f < LOW_DISK_BYTES);
        } else if !recording {
            disk.low = None;
        }
    }

    /// Automação estilo vMix: Auto Play ao entrar no ar, Auto Pause ao sair.
    fn handle_event(&self, event: &MixerEvent) {
        let inputs = self.inputs.read();
        let find =
            |id: Option<InputId>| id.and_then(|id| inputs.iter().find(|e| e.input.id() == id));
        match *event {
            MixerEvent::TransitionStarted { to, .. } => {
                if let Some(entry) = find(to)
                    && entry.auto_play
                {
                    entry.input.play();
                }
            }
            MixerEvent::ProgramChanged { previous, current } => {
                if previous != current
                    && let Some(entry) = find(previous)
                    && entry.auto_pause
                {
                    entry.input.pause();
                }
            }
            // Entrando numa camada de overlay. Título: animação de entrada (se ele
            // já está à mostra noutra camada, não repete a animação lá). Vídeo e
            // áudio: tocam sozinhos, como ao entrar no Output (e recomeçam se já
            // tinham chegado ao fim).
            MixerEvent::OverlayStarted { channel, input } => {
                let Some(entry) = find(Some(input)) else {
                    return;
                };
                if let Some(t) = entry.input.as_title() {
                    if t.input().is_out() || !self.title_shown_elsewhere(input, channel) {
                        t.input().play_in();
                    }
                } else if entry.auto_play {
                    if matches!(
                        entry.input.info(0).state,
                        sintonia_core::state::PlaybackState::Ended
                    ) {
                        entry.input.restart();
                    }
                    entry.input.play();
                }
            }
            // Saiu da camada: pausa, a não ser que continue no ar (Output, outra
            // camada ou entrando numa transição).
            MixerEvent::OverlayEnded { input, .. } => {
                let Some(entry) = find(Some(input)) else {
                    return;
                };
                if !entry.auto_pause || entry.input.as_title().is_some() {
                    return;
                }
                let status = self.mixer.status();
                let on_air = status.program == Some(input)
                    // Numa transição, quem está entrando é o Preview.
                    || (status.transition.is_some() && status.preview == Some(input))
                    || self
                        .mixer
                        .overlays()
                        .iter()
                        .any(|o| o.input == Some(input) && !o.leaving);
                if !on_air {
                    entry.input.pause();
                }
            }
        }
    }

    /// Põe o item `index` da PlayList no ar (com a transição dele).
    fn play_playlist_item(&self, index: usize) {
        let item = {
            let mut pl = self.playlist.lock();
            // Nada tocando: começa a lista escolhida.
            if pl.current.is_none() {
                pl.playing = pl.selected;
            }
            pl.playing().items.get(index).copied()
        };
        let Some(item) = item else {
            return;
        };
        let info = {
            let inputs = self.inputs.read();
            inputs
                .iter()
                .enumerate()
                .find(|(_, e)| e.input.id() == item.input)
                .map(|(i, e)| {
                    if item.from_start && e.input.info(i + 1).kind.has_timeline() {
                        e.input.restart();
                    }
                    e.input.info(i + 1)
                })
        };
        let Some(info) = info else {
            return;
        };
        if self.mixer.program() != Some(item.input) {
            self.mixer.transition_input(item.input, item.transition);
        }
        let time = item_time(&item, info.play_end(), info.play_start(), info.position);
        let mut pl = self.playlist.lock();
        pl.current = Some(index);
        pl.ends_at = Some(Instant::now() + time);
    }

    /// PlayList automática: quando o tempo do item acaba (ou o vídeo termina),
    /// vai para o próximo.
    fn playlist_tick(&self) {
        let (current, item, ends_at, manual) = {
            let pl = self.playlist.lock();
            let Some(cur) = pl.current else { return };
            let list = pl.playing();
            let Some(item) = list.items.get(cur).copied() else {
                return;
            };
            (cur, item, pl.ends_at, list.options.manual)
        };
        if manual {
            return;
        }
        let ended = self
            .inputs
            .read()
            .iter()
            .find(|e| e.input.id() == item.input)
            .is_some_and(|e| {
                item.duration_secs <= 0.0
                    && matches!(
                        e.input.info(0).state,
                        sintonia_core::state::PlaybackState::Ended
                    )
            });
        if !(ended || ends_at.is_some_and(|t| Instant::now() >= t)) {
            return;
        }
        let next = self.playlist.lock().playing().next_index(current);
        match next {
            Some(i) => self.play_playlist_item(i),
            None => {
                let mut pl = self.playlist.lock();
                pl.current = None;
                pl.ends_at = None;
            }
        }
    }

    /// Recalcula o texto de todos os títulos (fonte de dados mudou).
    fn refresh_titles(&self) {
        let data = &self.overlays.data;
        for e in self.inputs.read().iter() {
            if let Some(t) = e.input.as_title() {
                t.refresh(data);
            }
        }
    }

    /// Modelos alterados no Composer: os títulos feitos com eles mudam junto.
    fn update_title_models(&self, models: &[OverlayModel]) {
        let data = &self.overlays.data;
        for e in self.inputs.write().iter_mut() {
            if let Some(t) = e.input.as_title_mut()
                && let Some(m) = models.iter().find(|m| m.id == t.model_id())
            {
                t.update_model(m.clone(), data);
            }
        }
    }

    /// O título `input` está à mostra numa camada que não é `except` (ligada e
    /// sem esperar a própria animação de saída).
    fn title_shown_elsewhere(&self, input: InputId, except: usize) -> bool {
        self.mixer.overlays().iter().enumerate().any(|(c, o)| {
            c != except && o.input == Some(input) && !o.leaving && !self.overlays.out_pending(c)
        })
    }

    /// Tira a camada do ar. Título com animação de saída: anima primeiro e só
    /// então a camada sai (com o efeito dela). Se o mesmo título continua
    /// noutra camada, sai só com o efeito da camada: o desenho do título é um
    /// só, e animar a saída o apagaria da outra camada também.
    /// Automação e PlayList: tira todas as camadas, travadas inclusive.
    pub(crate) fn overlay_out_everything(&self) {
        for ch in 0..OVERLAY_CHANNELS {
            self.overlay_out(ch);
        }
    }

    /// Camada travada nas Configurações.
    pub(crate) fn layer_locked(&self, channel: usize) -> bool {
        self.settings
            .read()
            .overlays
            .channels
            .get(channel)
            .is_some_and(|c| c.locked)
    }

    /// Camada travada (0 a 3) em que a entrada está, no Output ou no Preview.
    pub(crate) fn input_locked_layer(&self, id: InputId) -> Option<usize> {
        let channels = self.settings.read().overlays.channels;
        self.mixer
            .overlays()
            .iter()
            .enumerate()
            .find(|(ch, o)| {
                channels.get(*ch).is_some_and(|c| c.locked)
                    && (o.input == Some(id) || o.preview == Some(id))
            })
            .map(|(ch, _)| ch)
    }

    pub(crate) fn overlay_out(&self, channel: usize) {
        let Some(input) = self.mixer.overlays().get(channel).and_then(|o| o.input) else {
            return;
        };
        if self.overlays.out_pending(channel) {
            return;
        }
        let out = {
            let inputs = self.inputs.read();
            inputs
                .iter()
                .find(|e| e.input.id() == input)
                .and_then(|e| e.input.as_title())
                .map(|t| t.input().out_duration())
        };
        match out {
            Some(_) if self.title_shown_elsewhere(input, channel) => {
                self.mixer.overlay_out(channel);
            }
            Some(d) if !d.is_zero() => {
                // Agenda antes de animar: quem vê o título saindo sempre acha o
                // pendente (a rotina de overlays depende disso).
                self.overlays.schedule(d, Pending::Out { channel, input });
                if let Some(t) = self
                    .inputs
                    .read()
                    .iter()
                    .find(|e| e.input.id() == input)
                    .and_then(|e| e.input.as_title())
                {
                    t.input().play_out();
                }
            }
            Some(_) => {
                self.mixer.overlay_out(channel);
                self.schedule_show(channel, input);
            }
            None => self.mixer.overlay_out(channel),
        }
    }

    /// Depois do efeito de saída da camada, o título volta a aparecer parado.
    fn schedule_show(&self, channel: usize, input: InputId) {
        let effect = self
            .settings
            .read()
            .overlays
            .channels
            .get(channel)
            .map_or(Duration::ZERO, |c| {
                Duration::from_millis(u64::from(c.effect_ms))
            });
        self.overlays
            .schedule(effect + Duration::from_millis(100), Pending::Show { input });
    }

    /// Rotina dos overlays (a cada quadro da UI e no supervisor): fontes de
    /// dados → títulos, saídas adiadas e tempo no ar de cada camada.
    fn overlay_tick(&self) {
        let Some(_running) = self.overlays.tick.try_lock() else {
            return;
        };
        // Garantia: a lista das camadas Entrada acompanha as entradas mesmo
        // que alguma mudança não tenha avisado.
        self.refresh_feeds();
        if self.overlays.data_changed() {
            self.refresh_titles();
        }
        for action in self.overlays.due() {
            match action {
                Pending::Out { channel, input } => {
                    if self.mixer.overlays().get(channel).and_then(|o| o.input) == Some(input) {
                        self.mixer.overlay_out(channel);
                    }
                    self.schedule_show(channel, input);
                }
                Pending::Show { input } => {
                    let on_air = self
                        .mixer
                        .overlays()
                        .iter()
                        .any(|o| o.input == Some(input) && !o.leaving);
                    if !on_air
                        && let Some(e) = self.inputs.read().iter().find(|e| e.input.id() == input)
                        && let Some(t) = e.input.as_title()
                    {
                        t.input().show();
                    }
                }
            }
        }
        // Proteção: título ligado numa camada (sem esperar saída) não pode ficar
        // apagado. Se algo o deixou assim, ele volta.
        let layers = self.mixer.overlays();
        for (ch, o) in layers.iter().enumerate() {
            let Some(input) = o.input else { continue };
            if o.leaving || self.overlays.out_pending(ch) {
                continue;
            }
            if let Some(t) = self
                .inputs
                .read()
                .iter()
                .find(|e| e.input.id() == input)
                .and_then(|e| e.input.as_title())
                && t.input().is_out()
                && !layers
                    .iter()
                    .enumerate()
                    .any(|(c, x)| x.input == Some(input) && self.overlays.out_pending(c))
            {
                tracing::debug!("título na camada {} estava apagado: mostrando", ch + 1);
                t.input().play_in();
            }
        }
        let channels = self.settings.read().overlays.channels;
        for (ch, o) in self.mixer.overlays().iter().enumerate() {
            let limit = channels.get(ch).map_or(0, |c| c.duration_secs);
            if limit > 0 && o.input.is_some() && !o.leaving && o.on_air_secs >= u64::from(limit) {
                self.overlay_out(ch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stream_label;

    /// O nome da entrada de stream mostra só protocolo e servidor: nem
    /// usuário/senha nem a chave do caminho.
    #[test]
    fn stream_label_has_no_user_password_or_key() {
        assert_eq!(
            stream_label("srt://operador:segredo1@10.0.0.5:9000?streamid=x"),
            "SRT · 10.0.0.5:9000"
        );
        assert_eq!(
            stream_label("rtmp://servidor.exemplo/live/chave"),
            "RTMP · servidor.exemplo"
        );
        assert_eq!(stream_label("srt://:9000"), "SRT · porta 9000");
    }
}
