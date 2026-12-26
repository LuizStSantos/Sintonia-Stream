//! Entrada de arquivo (vídeo, imagem ou áudio).
//!
//! Pipeline montado dinamicamente conforme as trilhas encontradas:
//!
//! ```text
//! uridecodebin ─┬─ vídeo: queue videoconvert videoscale caps(RGBA WxH) [imagefreeze] tee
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
use sintonia_core::look::InputLook;
use sintonia_core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_core::{FrameSlot, InputId, VideoFormat, VideoFrame};
use sintonia_mixer::SourceHandle;

use crate::branch::Branches;
use crate::error::{MediaError, MediaResult};
use crate::util::make;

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
    has_audio: Arc<AtomicBool>,
    has_video: Arc<AtomicBool>,
    duration_ns: AtomicU64,
    stop: AtomicBool,
    /// Pré-carregamento (preroll) concluído: todos os ramos existem.
    prerolled: AtomicBool,
    /// Play pedido antes do preroll: toca assim que ele terminar.
    play_pending: AtomicBool,
    /// O operador mandou tocar (e não pausou depois). Enquanto for verdade, um
    /// PAUSED momentâneo do pipeline (seek com flush, volta do loop) não é pausa.
    want_playing: AtomicBool,
    /// Mark In / Mark Out em nanossegundos (`UNKNOWN` = sem marca).
    mark_in_ns: AtomicU64,
    mark_out_ns: AtomicU64,
    /// Marcas definidas antes do preroll: vai para o Mark In quando ele terminar.
    mark_pending: AtomicBool,
}

impl Shared {
    fn mark(value: &AtomicU64) -> Option<u64> {
        match value.load(Ordering::Relaxed) {
            UNKNOWN => None,
            ns => Some(ns),
        }
    }

    fn mark_in(&self) -> Option<u64> {
        Self::mark(&self.mark_in_ns)
    }

    fn mark_out(&self) -> Option<u64> {
        Self::mark(&self.mark_out_ns)
    }
}

/// Busca com flush para `position_ns`. Antes do Mark Out, o trecho para nele
/// (o fim — EOS — chega na marca, e o loop volta ao Mark In); depois dele, toca
/// até o fim do arquivo.
fn seek_marked(
    pipeline: &gst::Pipeline,
    shared: &Shared,
    position_ns: u64,
    accurate: bool,
) -> Result<(), gst::glib::BoolError> {
    let stop = shared
        .mark_out()
        .filter(|out| *out > position_ns)
        .map(gst::ClockTime::from_nseconds);
    let mut flags = gst::SeekFlags::FLUSH;
    if accurate {
        flags |= gst::SeekFlags::ACCURATE;
    }
    pipeline.seek(
        1.0,
        flags,
        gst::SeekType::Set,
        Some(gst::ClockTime::from_nseconds(position_ns)),
        gst::SeekType::Set,
        stop,
    )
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
        crate::util::limit_decoder_threads(&decoder);
        if kind == InputKind::Image {
            crate::util::photo_uses_software_decoder(&decoder);
        }
        pipeline.add(&decoder)?;

        let handle = SourceHandle::new();
        let thumbnail = Arc::new(FrameSlot::new());
        let shared = Arc::new(Shared {
            state: Mutex::new(PlaybackState::Loading),
            looping: AtomicBool::new(kind == InputKind::Image),
            has_audio: Arc::new(AtomicBool::new(false)),
            has_video: Arc::new(AtomicBool::new(false)),
            duration_ns: AtomicU64::new(UNKNOWN),
            stop: AtomicBool::new(false),
            prerolled: AtomicBool::new(false),
            play_pending: AtomicBool::new(false),
            want_playing: AtomicBool::new(false),
            mark_in_ns: AtomicU64::new(UNKNOWN),
            mark_out_ns: AtomicU64::new(UNKNOWN),
            mark_pending: AtomicBool::new(false),
        });

        let branches = Branches {
            pipeline: pipeline.downgrade(),
            format,
            is_image: kind == InputKind::Image,
            live: false,
            want_video: true,
            want_audio: true,
            handle: handle.clone(),
            thumbnail: Arc::clone(&thumbnail),
            has_video: Arc::clone(&shared.has_video),
            has_audio: Arc::clone(&shared.has_audio),
            heads: Default::default(),
        };
        let shared_for_pads = Arc::clone(&shared);
        decoder.connect_pad_added(move |_, pad| {
            if let Err(e) = branches.on_pad_added(pad) {
                tracing::error!("falha ao montar ramo da entrada: {e}");
                *shared_for_pads.state.lock() = PlaybackState::Error(e.to_string());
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

    /// Ajustes de imagem (cor, key, posição) em uso.
    pub fn look(&self) -> InputLook {
        self.handle.look.look()
    }

    /// Muda os ajustes de imagem; o último quadro é redesenhado na hora
    /// (entrada pausada ou imagem também mostram a mudança).
    pub fn set_look(&self, look: InputLook) {
        self.handle
            .look
            .set(look, &self.handle.video, Some(&self.thumbnail));
    }

    /// Último quadro sem ajuste (conta-gotas do chroma key).
    pub fn raw_frame(&self) -> Option<Arc<VideoFrame>> {
        self.handle.look.raw_main()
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

    /// Mark In e Mark Out (o trecho que toca).
    pub fn marks(&self) -> (Option<Duration>, Option<Duration>) {
        (
            self.shared.mark_in().map(Duration::from_nanos),
            self.shared.mark_out().map(Duration::from_nanos),
        )
    }

    /// Define o trecho que toca: começa no Mark In e termina (ou volta, no loop)
    /// no Mark Out. `None` tira a marca. Uma saída antes da entrada é ignorada.
    /// Se a posição atual estiver fora do trecho, vai para o Mark In.
    pub fn set_marks(&self, mark_in: Option<Duration>, mark_out: Option<Duration>) {
        if self.kind == InputKind::Image {
            return;
        }
        let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(UNKNOWN - 1);
        let mut mark_in = mark_in.map(ns).filter(|n| *n > 0);
        let mut mark_out = mark_out.map(ns);
        if let Some(d) = Shared::mark(&self.shared.duration_ns) {
            mark_in = mark_in.filter(|n| *n < d);
            mark_out = mark_out.filter(|n| *n < d);
        }
        if let (Some(i), Some(o)) = (mark_in, mark_out)
            && o <= i
        {
            mark_out = None;
        }
        self.shared
            .mark_in_ns
            .store(mark_in.unwrap_or(UNKNOWN), Ordering::Relaxed);
        self.shared
            .mark_out_ns
            .store(mark_out.unwrap_or(UNKNOWN), Ordering::Relaxed);
        if !self.shared.prerolled.load(Ordering::Acquire) {
            self.shared.mark_pending.store(true, Ordering::Release);
            return;
        }
        // Reaplica o fim do trecho; fora dele, vai para o Mark In.
        let pos = self.position().map_or(0, ns);
        let start = mark_in.unwrap_or(0);
        let inside = pos >= start && mark_out.is_none_or(|o| pos < o);
        self.seek(Duration::from_nanos(if inside { pos } else { start }));
    }

    /// Início do trecho (Mark In, ou o começo do arquivo).
    fn start_point(&self) -> Duration {
        Duration::from_nanos(self.shared.mark_in().unwrap_or(0))
    }

    /// Inicia/retoma a reprodução. Se a mídia tinha terminado, recomeça do início
    /// (do Mark In, se houver).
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
            self.seek(self.start_point());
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
        // No meio de um seek (o pipeline refazendo o preroll) o GStreamer só
        // anota a pausa para depois e não mexe nos elementos: os appsinks sem
        // `async` continuam em PLAYING, soltando quadros e com a posição
        // andando com o relógio (a PlayList via o VT passar do Mark Out).
        for sink in self.pipeline.iterate_sinks().into_iter().flatten() {
            if sink.current_state() == gst::State::Playing
                && let Err(e) = sink.set_state(gst::State::Paused)
            {
                tracing::warn!(id = %self.id, "falha ao pausar {}: {e}", sink.name());
            }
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

    /// Volta ao início (ou ao Mark In) mantendo o estado atual (tocando/pausado).
    pub fn restart(&self) {
        self.seek(self.start_point());
    }

    /// Busca para `position` (preciso, com flush).
    pub fn seek(&self, position: Duration) {
        let target = u64::try_from(position.as_nanos()).unwrap_or(UNKNOWN - 1);
        self.handle.audio.lock().clear();
        match seek_marked(&self.pipeline, &self.shared, target, true) {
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
            gain_db: controls.gain_db(),
            channel_mode: controls.channel_mode(),
            muted: controls.is_muted(),
            audio_follow_video: controls.follows_video(),
            levels: controls.meter.levels(),
            device: None,
            audio_from: None,
            audio_users: Vec::new(),
            layers_audio: false,
            collapsed: false,
            mark_in: self.shared.mark_in().map(Duration::from_nanos),
            mark_out: self.shared.mark_out().map(Duration::from_nanos),
            category: None,
            click: sintonia_core::transition::ClickAction::Preview,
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
// Thread do bus: EOS (loop), erros, estado e duração.
// ---------------------------------------------------------------------------

/// Todos os appsinks receberam o EOS e não houve flush (seek) depois: o fim
/// vale. O appsink marca o fim ao receber o EOS e desmarca no flush.
fn sinks_at_end(pipeline: &gst::Pipeline) -> bool {
    pipeline
        .iterate_sinks()
        .into_iter()
        .flatten()
        .filter_map(|sink| sink.downcast::<gst_app::AppSink>().ok())
        .all(|sink| sink.is_eos())
}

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
                // EOS que entrou na fila do bus antes de um seek com flush (o
                // fim do trecho em loop, logo antes de desligar o loop e ir
                // para outro ponto) já não vale: o flush tirou o fim dos
                // appsinks e o vídeo segue tocando. Tratado como fim, a
                // entrada ficava "Terminou" tocando (a PlayList pularia o
                // item) — no Mac do CI, com o bus mais lento, acontecia.
                if !sinks_at_end(&pipeline) {
                    tracing::debug!(input = name, "EOS de antes de um seek: ignorado");
                    continue;
                }
                if shared.looping.load(Ordering::Relaxed) {
                    audio.lock().clear();
                    // Volta ao Mark In (preciso) ou ao começo (o mais rápido).
                    let start = shared.mark_in();
                    if let Err(e) =
                        seek_marked(&pipeline, shared, start.unwrap_or(0), start.is_some())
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
                    if shared.mark_pending.swap(false, Ordering::AcqRel)
                        && let Err(e) =
                            seek_marked(&pipeline, shared, shared.mark_in().unwrap_or(0), true)
                    {
                        tracing::warn!(input = name, "falha ao ir para o Mark In: {e}");
                    }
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

    /// Um EOS que chega ao bus sem os appsinks no fim (o de antes de um
    /// seek com flush) não encerra a entrada; o fim de verdade, sim.
    #[test]
    fn stale_eos_does_not_end_the_input() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("sintonia-eos-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("clipe.mkv");
        crate::testing::write_test_clip(&path, Duration::from_millis(1500), 320, 180)?;
        let input = FileInput::open(&path, VideoFormat::new(320, 180, 30, 1))?;
        let wait = |what: &str, cond: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !cond() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{what}: {:?}",
                    input.state()
                );
                thread::sleep(Duration::from_millis(20));
            }
        };
        input.play();
        wait("tocar", &|| input.state() == PlaybackState::Playing);
        // O EOS velho: na fila do bus, mas o vídeo segue tocando.
        input
            .pipeline
            .post_message(gst::message::Eos::builder().src(&input.pipeline).build())?;
        thread::sleep(Duration::from_millis(300));
        assert_eq!(
            input.state(),
            PlaybackState::Playing,
            "EOS velho encerrou a entrada"
        );
        wait("terminar", &|| input.state() == PlaybackState::Ended);
        drop(input);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    /// Foto JPEG decodifica no processador: no Mac, sem isso, o `vtdec_hw`
    /// (VideoToolbox) entrava e às vezes não soltava o quadro.
    #[test]
    fn jpeg_photo_uses_software_decoder() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("sintonia-foto-sw-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("retrato.jpg");
        crate::testing::write_test_image(&path, 1080, 1920, "ball")?;
        let input = FileInput::open(&path, VideoFormat::new(640, 360, 30, 1))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while input.source_handle().video.latest_with_seq().is_none() {
            assert!(std::time::Instant::now() < deadline, "a foto não abriu");
            thread::sleep(Duration::from_millis(20));
        }
        let decoders: Vec<gst::ElementFactory> = input
            .pipeline
            .iterate_recurse()
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| !e.is::<gst::Bin>())
            .filter_map(|e| e.factory())
            .filter(|f| f.has_type(gst::ElementFactoryType::DECODER))
            .collect();
        let names: Vec<String> = decoders.iter().map(|f| f.name().to_string()).collect();
        eprintln!("decodificadores da foto: {names:?}");
        assert!(!decoders.is_empty(), "sem decodificador no pipeline");
        assert!(
            !decoders.iter().any(crate::util::is_hardware_decoder),
            "foto num decodificador de hardware: {names:?}"
        );
        drop(input);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
