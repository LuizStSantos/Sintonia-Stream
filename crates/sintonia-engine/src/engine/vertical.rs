//! Saída vertical 9:16: um "barramento" registrado no mixer como mais uma
//! saída. A thread do mixer só enfileira o quadro (nunca bloqueia); a thread
//! `sintonia-vertical` desenha o quadro em pé (`sintonia_mixer::vertical`) e o
//! entrega às saídas verticais (destinos 9:16 e gravação) e à prévia da tela.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::Mutex;
use sintonia_core::vertical::{VerticalModel, VerticalSettings, vertical_format};
use sintonia_core::{FrameSlot, VideoFormat, VideoFrame};
use sintonia_mixer::{ProgramSink, ProgramTick, SinkId};

use super::{Engine, EngineError, EngineResult, Inner};

/// Tamanho da prévia da tela (monitor e janela da vertical).
const PREVIEW: (u32, u32) = (360, 640);
/// Quadros esperando a thread da vertical.
const QUEUE: usize = 6;
/// Acima disto na fila, a vertical repete o último quadro desenhado (o áudio
/// continua inteiro).
const BEHIND: usize = 2;

/// O que a thread da vertical precisa para desenhar.
struct Look {
    settings: VerticalSettings,
    /// Arte do "Fundo da marca", já decodificada.
    background: Option<Arc<VideoFrame>>,
}

struct Shared {
    format: VideoFormat,
    look: Mutex<Look>,
    outputs: Mutex<Vec<(u64, Arc<dyn ProgramSink>)>>,
    next_output: AtomicU64,
    /// Prévia para a tela (pequena; inteira com a tela cheia da vertical aberta).
    preview: FrameSlot,
    full_preview: AtomicBool,
    stop: AtomicBool,
    /// Quadros que não couberam na fila.
    dropped: AtomicU64,
}

/// Registrado no mixer: só enfileira.
struct BusSink {
    tx: Sender<ProgramTick>,
    shared: Arc<Shared>,
}

impl ProgramSink for BusSink {
    fn push(&self, tick: &ProgramTick) {
        if let Err(TrySendError::Full(_)) = self.tx.try_send(tick.clone()) {
            self.shared.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// A vertical ligada.
pub(super) struct VerticalBus {
    shared: Arc<Shared>,
    pub(super) sink: SinkId,
    thread: Option<JoinHandle<()>>,
}

impl VerticalBus {
    fn start(inner: &Inner, settings: &VerticalSettings) -> EngineResult<Self> {
        let shared = Arc::new(Shared {
            format: vertical_format(&inner.format),
            look: Mutex::new(Look {
                settings: settings.clone(),
                background: None,
            }),
            outputs: Mutex::new(Vec::new()),
            next_output: AtomicU64::new(1),
            preview: FrameSlot::new(),
            full_preview: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
        });
        let (tx, rx) = bounded(QUEUE);
        let thread = {
            let shared = Arc::clone(&shared);
            thread::Builder::new()
                .name("sintonia-vertical".into())
                .spawn(move || run(&shared, &rx))
                .map_err(|e| EngineError::InvalidCapture(format!("saída vertical: {e}")))?
        };
        let sink = inner.mixer.add_sink_with_overlays(
            Arc::new(BusSink {
                tx,
                shared: Arc::clone(&shared),
            }),
            settings.overlay_mask(),
        );
        let bus = Self {
            shared,
            sink,
            thread: Some(thread),
        };
        bus.load_background(settings.background.as_deref());
        tracing::info!(
            modelo = settings.model.label(),
            "saída vertical ligada ({}×{})",
            bus.shared.format.width,
            bus.shared.format.height
        );
        Ok(bus)
    }

    /// Liga uma saída vertical (destino 9:16 ou gravação).
    pub(super) fn attach(&self, sink: Arc<dyn ProgramSink>) -> u64 {
        let id = self.shared.next_output.fetch_add(1, Ordering::Relaxed);
        self.shared.outputs.lock().push((id, sink));
        id
    }

    pub(super) fn detach(&self, id: u64) {
        self.shared.outputs.lock().retain(|(i, _)| *i != id);
    }

    pub(super) fn has_outputs(&self) -> bool {
        !self.shared.outputs.lock().is_empty()
    }

    /// Novas configurações (modelo, ajustes, arte) valem no próximo quadro.
    fn update(&self, settings: &VerticalSettings) {
        let background_changed = {
            let mut look = self.shared.look.lock();
            let changed = look.settings.background != settings.background;
            look.settings = settings.clone();
            if changed {
                look.background = None;
            }
            changed
        };
        if background_changed {
            self.load_background(settings.background.as_deref());
        }
    }

    /// Decodifica a arte do "Fundo da marca" numa thread própria.
    fn load_background(&self, path: Option<&Path>) {
        let Some(path) = path.map(Path::to_path_buf) else {
            return;
        };
        let shared = Arc::downgrade(&self.shared);
        let spawned = thread::Builder::new()
            .name("sintonia-vertical-fundo".into())
            .spawn(move || {
                let frame = match load_image(&path) {
                    Ok(f) => Some(Arc::new(f)),
                    Err(e) => {
                        tracing::warn!(arquivo = %path.display(), "fundo da vertical: {e}");
                        None
                    }
                };
                if let Some(shared) = shared.upgrade() {
                    let mut look = shared.look.lock();
                    if look.settings.background.as_deref() == Some(path.as_path()) {
                        look.background = frame;
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("fundo da vertical: {e}");
        }
    }

    /// Para a thread (sem esperar: a thread termina sozinha em instantes).
    fn stop(mut self) -> Option<JoinHandle<()>> {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.preview.clear();
        self.thread.take()
    }
}

/// Imagem do disco em RGBA.
fn load_image(path: &Path) -> Result<VideoFrame, String> {
    let img = image::open(path).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = img.dimensions();
    VideoFrame::new(w, h, img.into_raw()).map_err(|e| e.to_string())
}

/// Thread da vertical: desenha e entrega cada quadro.
fn run(shared: &Shared, rx: &Receiver<ProgramTick>) {
    let mut last: Option<Arc<VideoFrame>> = None;
    while !shared.stop.load(Ordering::Acquire) {
        let Ok(tick) = rx.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        let (settings, background) = {
            let look = shared.look.lock();
            (look.settings.clone(), look.background.clone())
        };
        let outputs: Vec<Arc<dyn ProgramSink>> = shared
            .outputs
            .lock()
            .iter()
            .map(|(_, s)| Arc::clone(s))
            .collect();
        let behind = rx.len() > BEHIND;
        let full = !outputs.is_empty() || shared.full_preview.load(Ordering::Relaxed);
        let fmt = shared.format;
        if full {
            // Atrasada: repete o último quadro (o áudio segue inteiro).
            let frame = match (&last, behind) {
                (Some(prev), true) => Arc::clone(prev),
                _ => Arc::new(sintonia_mixer::vertical::render(
                    &tick.video,
                    fmt.width,
                    fmt.height,
                    &settings,
                    background.as_deref(),
                )),
            };
            if !outputs.is_empty() {
                let vtick = ProgramTick {
                    video: Arc::clone(&frame),
                    ..tick.clone()
                };
                for out in &outputs {
                    out.push(&vtick);
                }
            }
            if shared.full_preview.load(Ordering::Relaxed) {
                shared.preview.publish(Arc::clone(&frame));
            } else if !behind {
                shared
                    .preview
                    .publish(Arc::new(sintonia_mixer::vertical::render(
                        &frame,
                        PREVIEW.0,
                        PREVIEW.1,
                        &VerticalSettings {
                            model: VerticalModel::Esticar,
                            ..VerticalSettings::default()
                        },
                        None,
                    )));
            }
            last = Some(frame);
        } else {
            last = None;
            if !behind {
                shared
                    .preview
                    .publish(Arc::new(sintonia_mixer::vertical::render(
                        &tick.video,
                        PREVIEW.0,
                        PREVIEW.1,
                        &settings,
                        background.as_deref(),
                    )));
            }
        }
    }
}

impl Inner {
    /// Liga, atualiza ou desliga a vertical conforme `settings`.
    pub(super) fn apply_vertical(&self, settings: &VerticalSettings) -> EngineResult<()> {
        if !settings.enabled {
            self.stop_vertical();
            return Ok(());
        }
        let mut bus = self.vertical.lock();
        match bus.as_ref() {
            Some(b) => {
                b.update(settings);
                self.mixer
                    .set_sink_overlays(b.sink, settings.overlay_mask());
            }
            None => *bus = Some(VerticalBus::start(self, settings)?),
        }
        Ok(())
    }

    /// Liga a vertical (e salva) se estiver desligada: um destino 9:16 ou a
    /// automação precisam dela.
    pub(super) fn ensure_vertical(&self) -> EngineResult<()> {
        if self.vertical.lock().is_some() {
            return Ok(());
        }
        let settings = {
            let mut s = self.settings.write();
            s.vertical.enabled = true;
            s.clone()
        };
        if let Some(path) = &self.settings_path
            && let Err(e) = settings.save(path)
        {
            tracing::warn!("não foi possível salvar as configurações: {e}");
        }
        self.apply_vertical(&settings.vertical)
    }

    /// Desliga a vertical: para os destinos 9:16 e a gravação vertical.
    fn stop_vertical(&self) {
        if self.vertical.lock().is_none() {
            return;
        }
        let vertical_streams: Vec<usize> = self
            .streams
            .lock()
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.active
                    .as_ref()
                    .is_some_and(|a| matches!(a.sink, super::SinkRef::Vertical(_)))
            })
            .map(|(i, _)| i)
            .collect();
        for i in vertical_streams {
            self.stop_stream(i);
        }
        let rec = self.recording_vertical.lock().take();
        if let Some(rec) = rec {
            self.finish_recordings(
                vec![rec],
                sintonia_core::automation::RecordingOrigin::Gravacao,
            );
        }
        let Some(bus) = self.vertical.lock().take() else {
            return;
        };
        self.mixer.remove_sink(bus.sink);
        if let Some(h) = bus.stop() {
            self.finishing.lock().push(h);
        }
        tracing::info!("saída vertical desligada");
    }

    /// Liga `sink` ao barramento vertical (ligando a vertical se preciso).
    pub(super) fn attach_vertical(
        &self,
        sink: Arc<dyn ProgramSink>,
    ) -> EngineResult<super::SinkRef> {
        self.ensure_vertical()?;
        let bus = self.vertical.lock();
        let bus = bus
            .as_ref()
            .ok_or_else(|| EngineError::InvalidCapture("a saída vertical não ligou".into()))?;
        Ok(super::SinkRef::Vertical(bus.attach(sink)))
    }

    /// Formato da vertical deste projeto.
    pub(super) fn vertical_format(&self) -> VideoFormat {
        vertical_format(&self.format)
    }

    /// Caminho do arquivo vertical ao lado da gravação: "… vertical.mp4".
    pub(super) fn vertical_path(path: &Path) -> PathBuf {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Sintonia".into());
        let ext = path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        path.with_file_name(format!("{stem} vertical{ext}"))
    }
}

impl Engine {
    /// Configurações da vertical.
    pub fn vertical(&self) -> VerticalSettings {
        self.inner.settings.read().vertical.clone()
    }

    /// Liga/desliga a vertical (desligar para os destinos 9:16 e a gravação vertical).
    pub fn set_vertical_enabled(&self, enabled: bool) -> EngineResult<()> {
        self.update_settings(|s| s.vertical.enabled = enabled)
    }

    /// Troca o modelo da vertical (vale no próximo quadro, mesmo no ar).
    pub fn set_vertical_model(&self, model: VerticalModel) -> EngineResult<()> {
        self.update_settings(|s| s.vertical.model = model)
    }

    /// A vertical está ligada (barramento rodando).
    pub fn is_vertical_on(&self) -> bool {
        self.inner.vertical.lock().is_some()
    }

    /// Algum destino 9:16 ou a gravação vertical estão usando a vertical.
    pub fn is_vertical_busy(&self) -> bool {
        self.inner
            .vertical
            .lock()
            .as_ref()
            .is_some_and(VerticalBus::has_outputs)
    }

    /// Último quadro da prévia vertical (número de sequência e quadro).
    pub fn vertical_preview(&self) -> Option<(u64, Arc<VideoFrame>)> {
        let bus = self.inner.vertical.lock();
        bus.as_ref()
            .and_then(|b| b.shared.preview.latest_with_seq())
    }

    /// Prévia no tamanho inteiro (tela cheia da vertical aberta).
    pub fn set_vertical_full_preview(&self, full: bool) {
        if let Some(b) = self.inner.vertical.lock().as_ref() {
            b.shared.full_preview.store(full, Ordering::Relaxed);
        }
    }

    /// Formato da vertical (ex.: 1080×1920).
    pub fn vertical_format(&self) -> VideoFormat {
        self.inner.vertical_format()
    }

    /// Miniaturas dos 4 modelos (na ordem de `VerticalModel::ALL`) com o
    /// Output atual e os ajustes de `look` — pequenas, para a janela da vertical.
    pub fn vertical_samples(
        &self,
        look: &VerticalSettings,
        width: u32,
        height: u32,
    ) -> Option<Vec<Arc<VideoFrame>>> {
        let (_, program) = self.inner.mixer.program_frame()?;
        let background = self
            .inner
            .vertical
            .lock()
            .as_ref()
            .and_then(|b| b.shared.look.lock().background.clone());
        Some(
            VerticalModel::ALL
                .iter()
                .map(|&model| {
                    let l = VerticalSettings {
                        model,
                        ..look.clone()
                    };
                    Arc::new(sintonia_mixer::vertical::render(
                        &program,
                        width,
                        height,
                        &l,
                        background.as_deref(),
                    ))
                })
                .collect(),
        )
    }

    /// Mostra `look` na vertical sem salvar (prévia enquanto a janela da
    /// vertical está aberta). Liga a vertical se preciso; nunca desliga com
    /// destino 9:16 ou gravação vertical no ar.
    pub fn try_vertical(&self, look: &VerticalSettings) -> EngineResult<()> {
        let mut look = look.clone();
        look.enabled = look.enabled || self.is_vertical_busy();
        self.inner.apply_vertical(&look)
    }

    /// Estado da vertical para a interface (`None` = desligada).
    pub(super) fn vertical_status(&self) -> Option<super::VerticalStatus> {
        if self.inner.vertical.lock().is_none() {
            return None;
        }
        let settings = self.vertical();
        let streaming = self
            .inner
            .streams
            .lock()
            .iter()
            .filter(|s| {
                s.active.as_ref().is_some_and(|a| {
                    matches!(a.sink, super::SinkRef::Vertical(_)) && a.pipeline.state().is_active()
                })
            })
            .count();
        let recording = self
            .inner
            .recording_vertical
            .lock()
            .as_ref()
            .is_some_and(|a| a.pipeline.state().is_active());
        Some(super::VerticalStatus {
            monitor: settings.monitor,
            summary: settings.describe(&self.inner.format),
            streaming,
            recording,
        })
    }

    /// Quadros que a vertical deixou de desenhar por estar atrasada.
    pub fn vertical_dropped(&self) -> u64 {
        self.inner
            .vertical
            .lock()
            .as_ref()
            .map_or(0, |b| b.shared.dropped.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_file_sits_next_to_the_recording() {
        assert_eq!(
            Inner::vertical_path(Path::new("/g/Sintonia 2026-12-02 19-00-00.mp4")),
            PathBuf::from("/g/Sintonia 2026-12-02 19-00-00 vertical.mp4")
        );
    }
}
