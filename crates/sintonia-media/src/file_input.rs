//! Entrada de arquivo (vídeo, imagem ou áudio).
//!
//! Pipeline montado dinamicamente conforme as trilhas encontradas:
//!
//! ```text
//! uridecodebin ─┬─ vídeo: queue [imagefreeze] videoconvert videoscale caps(RGBA WxH) tee
//!               │          ├─ queue appsink(video)      → SourceHandle.video (mixer)
//!               │          └─ queue videorate(10fps) videoscale caps(RGBA 320xN) appsink(thumb)
//!               └─ áudio: queue audioconvert audioresample caps(F32 48k 2ch) appsink(audio)
//!                                                       → SourceHandle.audio (mixer)
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_core::{FrameSlot, InputId, VideoFormat, VideoFrame};
use sintonia_mixer::SourceHandle;

use crate::error::{MediaError, MediaResult};
use crate::util::{audio_caps, make, pad_media_type, rgba_caps, sample_to_f32, sample_to_frame};

/// Largura das miniaturas exibidas na lista de entradas.
const THUMB_WIDTH: u32 = 320;
/// Taxa máxima de atualização das miniaturas.
const THUMB_MAX_FPS: i32 = 10;
/// Sentinela de "duração desconhecida".
const UNKNOWN: u64 = u64::MAX;

const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "webp", "tga",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "wma", "aif", "aiff",
];

/// Deduz o tipo de entrada pela extensão do arquivo.
pub fn detect_kind(path: &Path) -> InputKind {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        InputKind::Image
    } else if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
        InputKind::Audio
    } else {
        InputKind::Video
    }
}

/// Estado compartilhado entre a API, os callbacks do GStreamer e a thread do bus.
#[derive(Debug)]
struct Shared {
    state: Mutex<PlaybackState>,
    looping: AtomicBool,
    has_audio: AtomicBool,
    has_video: AtomicBool,
    duration_ns: AtomicU64,
    stop: AtomicBool,
    /// Pré-carregamento (preroll) concluído: todos os ramos existem.
    prerolled: AtomicBool,
    /// Play pedido antes do preroll: toca assim que ele terminar.
    play_pending: AtomicBool,
    /// O operador mandou tocar (e não pausou depois). Enquanto for verdade, um
    /// PAUSED momentâneo do pipeline (seek com flush, volta do loop) não é pausa.
    want_playing: AtomicBool,
}

/// Uma entrada de arquivo com seu próprio pipeline GStreamer.
pub struct FileInput {
    id: InputId,
    path: PathBuf,
    title: String,
    kind: InputKind,
    pipeline: gst::Pipeline,
    handle: SourceHandle,
    thumbnail: Arc<FrameSlot>,
    shared: Arc<Shared>,
    bus_thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for FileInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileInput")
            .field("id", &self.id)
            .field("path", &self.path)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl FileInput {
    /// Abre o arquivo e deixa a entrada pausada no primeiro quadro
    /// (imagens já começam "tocando", pois são estáticas).
    pub fn open(path: &Path, format: VideoFormat) -> MediaResult<Self> {
        if !path.is_file() {
            return Err(MediaError::FileNotFound(path.to_owned()));
        }
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let id = InputId::next();
        let kind = detect_kind(&path);
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Entrada".to_owned());

        let uri = gst::glib::filename_to_uri(&path, None)
            .map_err(|e| MediaError::Gst(format!("caminho inválido: {e}")))?;

        let pipeline = gst::Pipeline::with_name(&format!("input-{}", id.raw()));
        let decoder = make("uridecodebin")?;
        decoder.set_property("uri", uri.as_str());
        pipeline.add(&decoder)?;

        let handle = SourceHandle::new();
        let thumbnail = Arc::new(FrameSlot::new());
        let shared = Arc::new(Shared {
            state: Mutex::new(PlaybackState::Loading),
            looping: AtomicBool::new(kind == InputKind::Image),
            has_audio: AtomicBool::new(false),
            has_video: AtomicBool::new(false),
            duration_ns: AtomicU64::new(UNKNOWN),
            stop: AtomicBool::new(false),
            prerolled: AtomicBool::new(false),
            play_pending: AtomicBool::new(false),
            want_playing: AtomicBool::new(false),
        });

        let branch_ctx = BranchContext {
            pipeline: pipeline.downgrade(),
            format,
            is_image: kind == InputKind::Image,
            handle: handle.clone(),
            thumbnail: Arc::clone(&thumbnail),
            shared: Arc::clone(&shared),
        };
        decoder.connect_pad_added(move |_, pad| {
            if let Err(e) = branch_ctx.on_pad_added(pad) {
                tracing::error!("falha ao montar ramo da entrada: {e}");
                *branch_ctx.shared.state.lock() = PlaybackState::Error(e.to_string());
            }
        });

        let bus = pipeline
            .bus()
            .ok_or_else(|| MediaError::Gst("pipeline sem bus".into()))?;
        let bus_thread = {
            let pipeline = pipeline.downgrade();
            let shared = Arc::clone(&shared);
            let audio = handle.audio.clone();
            let name = title.clone();
            thread::Builder::new()
                .name(format!("input-bus-{}", id.raw()))
                .spawn(move || bus_loop(&bus, &pipeline, &shared, &audio, &name))
                .map_err(|e| MediaError::Gst(format!("thread do bus: {e}")))?
        };

        let initial = if kind == InputKind::Image {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        if let Err(e) = pipeline.set_state(initial) {
            let _ = pipeline.set_state(gst::State::Null);
            return Err(e.into());
        }

        tracing::info!(%id, path = %path.display(), ?kind, "entrada aberta");
        Ok(Self {
            id,
            path,
            title,
            kind,
            pipeline,
            handle,
            thumbnail,
            shared,
            bus_thread: Some(bus_thread),
        })
    }

    pub fn id(&self) -> InputId {
        self.id
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    pub fn kind(&self) -> InputKind {
        self.kind
    }

    /// Ponto de conexão com o mixer.
    pub fn source_handle(&self) -> SourceHandle {
        self.handle.clone()
    }

    /// Miniatura mais recente (com número de sequência).
    pub fn thumbnail(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.thumbnail.latest_with_seq()
    }

    pub fn state(&self) -> PlaybackState {
        self.shared.state.lock().clone()
    }

    pub fn has_audio(&self) -> bool {
        self.shared.has_audio.load(Ordering::Relaxed)
    }

    pub fn has_video(&self) -> bool {
        self.shared.has_video.load(Ordering::Relaxed)
    }

    pub fn looping(&self) -> bool {
        self.shared.looping.load(Ordering::Relaxed)
    }

    pub fn set_looping(&self, looping: bool) {
        self.shared.looping.store(looping, Ordering::Relaxed);
    }

    /// Posição atual de reprodução.
    pub fn position(&self) -> Option<Duration> {
        self.pipeline
            .query_position::<gst::ClockTime>()
            .map(|t| Duration::from_nanos(t.nseconds()))
    }

    /// Duração total (se conhecida).
    pub fn duration(&self) -> Option<Duration> {
        match self.shared.duration_ns.load(Ordering::Relaxed) {
            UNKNOWN => None,
            ns => Some(Duration::from_nanos(ns)),
        }
    }

    /// Inicia/retoma a reprodução. Se a mídia tinha terminado, recomeça do início.
    pub fn play(&self) {
        if self.kind == InputKind::Image {
            return;
        }
        // Ir para PLAYING durante o preroll faz o ramo de áudio (criado
        // dinamicamente) entrar sem a base de tempo do pipeline: ele despeja o
        // áudio de uma vez e depois fica mudo. Então só tocamos depois do preroll.
        self.shared.want_playing.store(true, Ordering::Release);
        if !self.shared.prerolled.load(Ordering::Acquire) {
            self.shared.play_pending.store(true, Ordering::Release);
            return;
        }
        if matches!(self.state(), PlaybackState::Ended) {
            self.seek(Duration::ZERO);
        }
        if let Err(e) = self.pipeline.set_state(gst::State::Playing) {
            tracing::warn!(id = %self.id, "falha ao tocar: {e}");
        }
    }

    /// Pausa a reprodução.
    pub fn pause(&self) {
        if self.kind == InputKind::Image {
            return;
        }
        self.shared.play_pending.store(false, Ordering::Release);
        self.shared.want_playing.store(false, Ordering::Release);
        if let Err(e) = self.pipeline.set_state(gst::State::Paused) {
            tracing::warn!(id = %self.id, "falha ao pausar: {e}");
        }
    }

    /// Alterna entre tocar e pausar.
    pub fn toggle_play(&self) {
        if self.state().is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Volta ao início mantendo o estado atual (tocando/pausado).
    pub fn restart(&self) {
        self.seek(Duration::ZERO);
    }

    /// Busca para `position` (preciso, com flush).
    pub fn seek(&self, position: Duration) {
        let target =
            gst::ClockTime::from_nseconds(u64::try_from(position.as_nanos()).unwrap_or(u64::MAX));
        self.handle.audio.lock().clear();
        match self
            .pipeline
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, target)
        {
            Ok(()) => {
                let mut st = self.shared.state.lock();
                if matches!(*st, PlaybackState::Ended) {
                    let (_, current, _) = self.pipeline.state(gst::ClockTime::ZERO);
                    *st = if current == gst::State::Playing {
                        PlaybackState::Playing
                    } else {
                        PlaybackState::Paused
                    };
                }
            }
            Err(e) => tracing::warn!(id = %self.id, "falha no seek: {e}"),
        }
    }

    /// Snapshot para a interface.
    pub fn info(&self, number: usize) -> InputInfo {
        let controls = &self.handle.controls;
        InputInfo {
            id: self.id,
            number,
            title: self.title.clone(),
            path: self.path.clone(),
            kind: self.kind,
            state: self.state(),
            position: self.position(),
            duration: self.duration(),
            looping: self.looping(),
            has_audio: self.has_audio(),
            has_video: self.has_video(),
            volume: controls.volume.get(),
            muted: controls.is_muted(),
            audio_follow_video: controls.follows_video(),
            levels: controls.meter.levels(),
        }
    }
}

impl Drop for FileInput {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.pipeline.set_state(gst::State::Null);
        if let Some(t) = self.bus_thread.take() {
            let _ = t.join();
        }
        tracing::info!(id = %self.id, "entrada fechada");
    }
}

// ---------------------------------------------------------------------------
// Montagem dinâmica dos ramos
// ---------------------------------------------------------------------------

struct BranchContext {
    pipeline: gst::glib::WeakRef<gst::Pipeline>,
    format: VideoFormat,
    is_image: bool,
    handle: SourceHandle,
    thumbnail: Arc<FrameSlot>,
    shared: Arc<Shared>,
}

impl BranchContext {
    fn on_pad_added(&self, pad: &gst::Pad) -> MediaResult<()> {
        let Some(pipeline) = self.pipeline.upgrade() else {
            return Ok(());
        };
        let Some(media) = pad_media_type(pad) else {
            return Ok(());
        };
        if media.starts_with("video/") && !self.shared.has_video.swap(true, Ordering::AcqRel) {
            self.build_video(&pipeline, pad)
        } else if media.starts_with("audio/") && !self.shared.has_audio.swap(true, Ordering::AcqRel)
        {
            self.build_audio(&pipeline, pad)
        } else {
            Ok(())
        }
    }

    fn build_video(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<()> {
        let (w, h) = (self.format.width, self.format.height);
        let thumb_h = ((THUMB_WIDTH * h / w.max(1)) / 2 * 2).max(2);

        let queue = make("queue")?;
        let freeze = if self.is_image {
            Some(make("imagefreeze")?)
        } else {
            None
        };
        let convert = make("videoconvert")?;
        let scale = make("videoscale")?;
        let caps = make("capsfilter")?;
        caps.set_property("caps", rgba_caps(w, h));
        let tee = make("tee")?;

        // Ramo principal → mixer.
        let main_queue = make("queue")?;
        main_queue.set_property("max-size-buffers", 2u32);
        let main_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(w, h))
            .sync(true)
            .max_buffers(1)
            .drop(true)
            .build();
        let slot = Arc::clone(&self.handle.video);
        let slot_preroll = Arc::clone(&slot);
        main_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        slot.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        slot_preroll.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        // Ramo de miniatura → lista de entradas da UI.
        let thumb_queue = make("queue")?;
        thumb_queue.set_property("max-size-buffers", 1u32);
        thumb_queue.set_property_from_str("leaky", "downstream");
        let rate = make("videorate")?;
        rate.set_property("drop-only", true);
        rate.set_property("max-rate", THUMB_MAX_FPS);
        let thumb_scale = make("videoscale")?;
        let thumb_sink = gst_app::AppSink::builder()
            .caps(&rgba_caps(THUMB_WIDTH, thumb_h))
            .sync(true)
            .max_buffers(1)
            .drop(true)
            .build();
        let thumb = Arc::clone(&self.thumbnail);
        let thumb_preroll = Arc::clone(&thumb);
        thumb_sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .new_preroll(move |sink| {
                    let sample = sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?;
                    if let Some(frame) = sample_to_frame(&sample) {
                        thumb_preroll.publish(Arc::new(frame));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        let main_sink = main_sink.upcast::<gst::Element>();
        let thumb_sink = thumb_sink.upcast::<gst::Element>();

        let mut head: Vec<&gst::Element> = vec![&queue];
        if let Some(f) = &freeze {
            head.push(f);
        }
        head.extend([&convert, &scale, &caps, &tee]);
        let main = [&main_queue, &main_sink];
        let thumbs = [&thumb_queue, &rate, &thumb_scale, &thumb_sink];

        let all: Vec<&gst::Element> = head
            .iter()
            .chain(main.iter())
            .chain(thumbs.iter())
            .copied()
            .collect();
        pipeline.add_many(all.iter().copied())?;
        gst::Element::link_many(head.iter().copied())?;
        gst::Element::link_many([&tee, &main_queue, &main_sink])?;
        gst::Element::link_many([&tee, &thumb_queue, &rate, &thumb_scale, &thumb_sink])?;
        for e in &all {
            e.sync_state_with_parent()?;
        }
        link_pad(pad, &queue)
    }

    fn build_audio(&self, pipeline: &gst::Pipeline, pad: &gst::Pad) -> MediaResult<()> {
        let queue = make("queue")?;
        let convert = make("audioconvert")?;
        let resample = make("audioresample")?;
        let sink = gst_app::AppSink::builder()
            .caps(&audio_caps())
            .sync(true)
            .build();
        let ring = self.handle.audio.clone();
        let mut scratch = Vec::new();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    if sample_to_f32(&sample, &mut scratch) {
                        ring.lock().push(&scratch);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let sink = sink.upcast::<gst::Element>();
        let chain = [&queue, &convert, &resample, &sink];
        pipeline.add_many(chain)?;
        gst::Element::link_many(chain)?;
        for e in chain {
            e.sync_state_with_parent()?;
        }
        link_pad(pad, &queue)
    }
}

fn link_pad(pad: &gst::Pad, element: &gst::Element) -> MediaResult<()> {
    let sink_pad = element
        .static_pad("sink")
        .ok_or_else(|| MediaError::Gst("elemento sem pad 'sink'".into()))?;
    pad.link(&sink_pad)
        .map(|_| ())
        .map_err(|e| MediaError::Gst(format!("falha ao ligar pads: {e:?}")))
}

// ---------------------------------------------------------------------------
// Thread do bus: EOS (loop), erros, estado e duração.
// ---------------------------------------------------------------------------

fn bus_loop(
    bus: &gst::Bus,
    pipeline: &gst::glib::WeakRef<gst::Pipeline>,
    shared: &Shared,
    audio: &sintonia_core::audio::SharedAudioRing,
    name: &str,
) {
    use gst::MessageView;

    while !shared.stop.load(Ordering::Acquire) {
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(100)) else {
            continue;
        };
        let Some(pipeline) = pipeline.upgrade() else {
            break;
        };
        match msg.view() {
            MessageView::Eos(_) => {
                if shared.looping.load(Ordering::Relaxed) {
                    audio.lock().clear();
                    if let Err(e) =
                        pipeline.seek_simple(gst::SeekFlags::FLUSH, gst::ClockTime::ZERO)
                    {
                        tracing::warn!(input = name, "falha ao reiniciar loop: {e}");
                    }
                } else {
                    *shared.state.lock() = PlaybackState::Ended;
                }
            }
            MessageView::Error(err) => {
                let text = err.error().to_string();
                tracing::error!(input = name, debug = ?err.debug(), "erro na entrada: {text}");
                *shared.state.lock() = PlaybackState::Error(text);
            }
            MessageView::AsyncDone(_) | MessageView::DurationChanged(_) => {
                if let Some(d) = pipeline.query_duration::<gst::ClockTime>() {
                    shared.duration_ns.store(d.nseconds(), Ordering::Relaxed);
                }
                if matches!(msg.view(), MessageView::AsyncDone(_)) {
                    shared.prerolled.store(true, Ordering::Release);
                    if shared.play_pending.swap(false, Ordering::AcqRel)
                        && let Err(e) = pipeline.set_state(gst::State::Playing)
                    {
                        tracing::warn!(input = name, "falha ao tocar após o preroll: {e}");
                    }
                }
            }
            MessageView::StateChanged(sc)
                if msg.src() == Some(pipeline.upcast_ref::<gst::Object>()) =>
            {
                let mut st = shared.state.lock();
                if matches!(*st, PlaybackState::Error(_) | PlaybackState::Ended) {
                    continue;
                }
                match sc.current() {
                    gst::State::Playing => *st = PlaybackState::Playing,
                    // Um seek com flush (ex.: a volta do loop) passa por PAUSED a caminho
                    // de PLAYING; isso não é uma pausa de verdade e não deve piscar na tela.
                    gst::State::Paused if shared.want_playing.load(Ordering::Acquire) => {}
                    gst::State::Paused => *st = PlaybackState::Paused,
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_by_extension() {
        assert_eq!(detect_kind(Path::new("a/b/logo.PNG")), InputKind::Image);
        assert_eq!(detect_kind(Path::new("musica.mp3")), InputKind::Audio);
        assert_eq!(detect_kind(Path::new("clipe.mp4")), InputKind::Video);
        assert_eq!(detect_kind(Path::new("sem_extensao")), InputKind::Video);
    }
}
