//! Implementação da engine.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use parking_lot::{Mutex, RwLock};
use sintonia_core::settings::{STREAM_DESTINATIONS, Settings, StreamProtocol};
use sintonia_core::state::{InputInfo, InputKind, MixerStatus, OutputInfo};
use sintonia_core::{InputId, TransitionConfig, VideoFormat, VideoFrame};
use sintonia_media::FileInput;
use sintonia_mixer::{Mixer, MixerEvent, SinkId};
use sintonia_output::{OutputConfig, OutputPipeline, OutputTarget};

use crate::error::{EngineError, EngineResult};

/// Tempo máximo para finalizar uma saída (gravar o índice do MP4, fechar o RTMP...).
const OUTPUT_STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Informações de diagnóstico exibidas na interface.
#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    pub gstreamer_version: String,
    /// Elementos GStreamer obrigatórios que não foram encontrados.
    pub missing_elements: Vec<String>,
    pub video_encoders: Vec<String>,
    pub audio_encoders: Vec<String>,
}

/// Tudo que a interface precisa para desenhar um quadro.
#[derive(Debug, Clone)]
pub struct EngineSnapshot {
    pub inputs: Vec<InputInfo>,
    pub mixer: MixerStatus,
    pub streams: Vec<OutputInfo>,
    pub recording: OutputInfo,
}

struct InputEntry {
    input: FileInput,
    auto_play: bool,
    auto_pause: bool,
}

struct ActiveOutput {
    pipeline: OutputPipeline,
    sink: SinkId,
}

struct Inner {
    format: VideoFormat,
    settings: RwLock<Settings>,
    settings_path: Option<PathBuf>,
    mixer: Mixer,
    inputs: RwLock<Vec<InputEntry>>,
    streams: Mutex<Vec<Option<ActiveOutput>>>,
    recording: Mutex<Option<ActiveOutput>>,
    /// Saídas sendo finalizadas em segundo plano.
    finishing: Mutex<Vec<JoinHandle<()>>>,
    diagnostics: Diagnostics,
    stop: AtomicBool,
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
    /// Inicializa o GStreamer, o mixer e a automação.
    ///
    /// `settings_path`: onde salvar alterações de configuração (`None` = não persiste).
    pub fn new(settings: Settings, settings_path: Option<PathBuf>) -> EngineResult<Self> {
        sintonia_media::init()?;
        let format = settings.video;
        let mixer = Mixer::start(format)?;

        let mut required: Vec<&str> = sintonia_media::REQUIRED_ELEMENTS.to_vec();
        required.extend(["appsrc", "h264parse", "aacparse", "flvmux", "mp4mux"]);
        let diagnostics = Diagnostics {
            gstreamer_version: sintonia_media::gstreamer_version(),
            missing_elements: sintonia_media::missing_elements(&required),
            video_encoders: sintonia_output::available_video_encoders()
                .iter()
                .map(|e| format!("{} ({})", e.label, e.factory))
                .collect(),
            audio_encoders: sintonia_output::available_audio_encoders()
                .iter()
                .map(|e| format!("{} ({})", e.label, e.factory))
                .collect(),
        };
        if !diagnostics.missing_elements.is_empty() {
            tracing::warn!(missing = ?diagnostics.missing_elements, "elementos GStreamer ausentes");
        }

        let events = mixer.events();
        let inner = Arc::new(Inner {
            format,
            settings: RwLock::new(settings),
            settings_path,
            mixer,
            inputs: RwLock::new(Vec::new()),
            streams: Mutex::new((0..STREAM_DESTINATIONS).map(|_| None).collect()),
            recording: Mutex::new(None),
            finishing: Mutex::new(Vec::new()),
            diagnostics,
            stop: AtomicBool::new(false),
        });

        let weak = Arc::downgrade(&inner);
        let event_thread = thread::Builder::new()
            .name("sintonia-automation".into())
            .spawn(move || {
                loop {
                    let Some(inner) = weak.upgrade() else { break };
                    if inner.stop.load(Ordering::Acquire) {
                        break;
                    }
                    drop(inner);
                    match events.recv_timeout(Duration::from_millis(100)) {
                        Ok(event) => {
                            if let Some(inner) = weak.upgrade() {
                                inner.handle_event(&event);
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

    /// Altera as configurações e as salva em disco (se houver caminho).
    pub fn update_settings(&self, update: impl FnOnce(&mut Settings)) -> EngineResult<()> {
        let snapshot = {
            let mut s = self.inner.settings.write();
            update(&mut s);
            s.clone()
        };
        if let Some(path) = &self.inner.settings_path {
            snapshot.save(path)?;
        }
        Ok(())
    }

    /// Estado completo para a interface.
    pub fn snapshot(&self) -> EngineSnapshot {
        EngineSnapshot {
            inputs: self.inputs(),
            mixer: self.inner.mixer.status(),
            streams: self.stream_infos(),
            recording: self.recording_info(),
        }
    }

    // ------------------------------------------------------------ entradas

    /// Adiciona um arquivo (vídeo, imagem ou áudio) como nova entrada.
    pub fn add_file_input(&self, path: &Path) -> EngineResult<InputId> {
        let input = FileInput::open(path, self.inner.format)?;
        let id = input.id();
        let kind = input.kind();
        let handle = input.source_handle();
        // Áudio puro (trilha sonora) fica sempre no master; vídeo segue o vídeo.
        handle.controls.set_follow_video(kind != InputKind::Audio);
        self.inner.mixer.add_source(id, handle);
        self.inner.inputs.write().push(InputEntry {
            input,
            auto_play: kind == InputKind::Video,
            auto_pause: kind == InputKind::Video,
        });
        Ok(id)
    }

    /// Fecha e remove uma entrada.
    pub fn remove_input(&self, id: InputId) {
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
    }

    /// Lista de entradas na ordem de exibição.
    pub fn inputs(&self) -> Vec<InputInfo> {
        self.inner
            .inputs
            .read()
            .iter()
            .enumerate()
            .map(|(i, e)| e.input.info(i + 1))
            .collect()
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
        self.with_input(id, FileInput::thumbnail).ok().flatten()
    }

    fn with_input<R>(&self, id: InputId, f: impl FnOnce(&FileInput) -> R) -> EngineResult<R> {
        let inputs = self.inner.inputs.read();
        inputs
            .iter()
            .find(|e| e.input.id() == id)
            .map(|e| f(&e.input))
            .ok_or(EngineError::InputNotFound(id))
    }

    pub fn play(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, FileInput::play)
    }

    pub fn pause(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, FileInput::pause)
    }

    pub fn toggle_play(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, FileInput::toggle_play)
    }

    pub fn restart(&self, id: InputId) -> EngineResult<()> {
        self.with_input(id, FileInput::restart)
    }

    pub fn seek(&self, id: InputId, position: Duration) -> EngineResult<()> {
        self.with_input(id, |i| i.seek(position))
    }

    pub fn set_looping(&self, id: InputId, looping: bool) -> EngineResult<()> {
        self.with_input(id, |i| i.set_looping(looping))
    }

    pub fn set_volume(&self, id: InputId, volume: f32) -> EngineResult<()> {
        self.with_input(id, |i| {
            i.source_handle()
                .controls
                .volume
                .set(volume.clamp(0.0, 2.0));
        })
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
        self.inner.mixer.status()
    }

    pub fn preview_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.inner.mixer.preview_frame()
    }

    pub fn program_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.inner.mixer.program_frame()
    }

    // ------------------------------------------------------------ stream

    /// Inicia todos os destinos habilitados e configurados.
    /// Destinos que falharem são reportados, mas não impedem os demais.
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
        let errors: Vec<String> = candidates
            .into_iter()
            .filter_map(|i| {
                self.start_stream_destination(i)
                    .err()
                    .map(|e| format!("Destino {}: {e}", i + 1))
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(EngineError::Multiple(errors.join("\n")))
        }
    }

    /// Inicia um destino específico (0..3).
    pub fn start_stream_destination(&self, index: usize) -> EngineResult<()> {
        let dest = self
            .inner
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
        let mut streams = self.inner.streams.lock();
        if streams
            .get(index)
            .is_some_and(|s| s.as_ref().is_some_and(|a| a.pipeline.state().is_active()))
        {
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
        let pipeline = OutputPipeline::start(&OutputConfig {
            target,
            encoder: dest.encoder,
            format: self.inner.format,
            detail: dest.display_url(),
        })?;
        let sink = self.inner.mixer.add_sink(pipeline.feeder());
        let previous = streams
            .get_mut(index)
            .and_then(|slot| slot.replace(ActiveOutput { pipeline, sink }));
        drop(streams);
        if let Some(old) = previous {
            self.finish_in_background(old);
        }
        Ok(())
    }

    /// Para um destino específico.
    pub fn stop_stream_destination(&self, index: usize) {
        let active = self
            .inner
            .streams
            .lock()
            .get_mut(index)
            .and_then(Option::take);
        if let Some(active) = active {
            self.finish_in_background(active);
        }
    }

    /// Para todos os destinos.
    pub fn stop_streaming(&self) {
        for i in 0..STREAM_DESTINATIONS {
            self.stop_stream_destination(i);
        }
    }

    /// Verdadeiro se algum destino está ativo.
    pub fn is_streaming(&self) -> bool {
        self.inner
            .streams
            .lock()
            .iter()
            .flatten()
            .any(|a| a.pipeline.state().is_active())
    }

    /// Botão "Stream": liga se nada estiver no ar; senão desliga tudo.
    pub fn toggle_streaming(&self) -> EngineResult<()> {
        let any = self.inner.streams.lock().iter().any(Option::is_some);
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
            .map(|(i, slot)| match slot {
                Some(a) => a.pipeline.info(),
                None => OutputInfo {
                    detail: settings
                        .stream
                        .destinations
                        .get(i)
                        .map(|d| d.display_url())
                        .unwrap_or_default(),
                    ..OutputInfo::default()
                },
            })
            .collect()
    }

    // ------------------------------------------------------------ gravação

    /// Inicia a gravação e devolve o caminho do arquivo.
    pub fn start_recording(&self) -> EngineResult<PathBuf> {
        let mut recording = self.inner.recording.lock();
        if let Some(active) = recording.as_ref()
            && active.pipeline.state().is_active()
        {
            return Ok(PathBuf::from(active.pipeline.info().detail));
        }
        let rec = self.inner.settings.read().recording.clone();
        std::fs::create_dir_all(&rec.directory).map_err(|source| EngineError::RecordingDir {
            path: rec.directory.clone(),
            source,
        })?;
        let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S");
        let path = rec
            .directory
            .join(format!("Sintonia {stamp}.{}", rec.container.extension()));
        let pipeline = OutputPipeline::start(&OutputConfig {
            target: OutputTarget::File {
                path: path.clone(),
                container: rec.container,
            },
            encoder: rec.encoder,
            format: self.inner.format,
            detail: path.display().to_string(),
        })?;
        let sink = self.inner.mixer.add_sink(pipeline.feeder());
        let previous = recording.replace(ActiveOutput { pipeline, sink });
        drop(recording);
        if let Some(old) = previous {
            self.finish_in_background(old);
        }
        tracing::info!(path = %path.display(), "gravação iniciada");
        Ok(path)
    }

    /// Para a gravação (o arquivo é finalizado em segundo plano).
    pub fn stop_recording(&self) {
        let active = self.inner.recording.lock().take();
        if let Some(active) = active {
            self.finish_in_background(active);
        }
    }

    pub fn is_recording(&self) -> bool {
        self.inner
            .recording
            .lock()
            .as_ref()
            .is_some_and(|a| a.pipeline.state().is_active())
    }

    /// Botão "Record".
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

    // ------------------------------------------------------------ ciclo de vida

    fn finish_in_background(&self, active: ActiveOutput) {
        self.inner.mixer.remove_sink(active.sink);
        let mut pipeline = active.pipeline;
        let handle = thread::Builder::new()
            .name("output-finish".into())
            .spawn(move || pipeline.stop(OUTPUT_STOP_TIMEOUT));
        match handle {
            Ok(h) => {
                let mut finishing = self.inner.finishing.lock();
                finishing.retain(|h| !h.is_finished());
                finishing.push(h);
            }
            Err(e) => tracing::error!("não foi possível finalizar a saída em segundo plano: {e}"),
        }
    }

    /// Para todas as saídas (aguardando a finalização dos arquivos) e fecha as entradas.
    pub fn shutdown(&self) {
        self.stop_streaming();
        self.stop_recording();
        let pending: Vec<_> = self.inner.finishing.lock().drain(..).collect();
        for h in pending {
            let _ = h.join();
        }
        self.inner.inputs.write().clear();
        self.inner.stop.store(true, Ordering::Release);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
        if let Some(t) = self.event_thread.take() {
            let _ = t.join();
        }
    }
}

impl Inner {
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
        }
    }
}
