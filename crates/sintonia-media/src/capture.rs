//! Entrada ao vivo: câmera (USB, virtual), Blackmagic, NDI, microfone ou gerador.
//!
//! ```text
//! vídeo:  <câmera> ─ capsfilter(modo) ─ decodebin ─┐   (MJPEG/H.264 de webcams)
//!         <placa/outro dispositivo> ─ decodebin ───┤
//!         ndisrc ─ ndisrcdemux ─ vídeo / áudio ─────┤
//!         videotestsrc (barras de cor) ─────────────┤─ ramos comuns (branch.rs)
//!         appsrc ← auxiliar do navegador (vídeo/áudio)┤   (browser.rs)
//! áudio:  decklinkaudiosrc (embutido na Blackmagic) ┤
//!         <microfone/placa de som> | audiotestsrc ──┘
//! ```
//!
//! Fontes ao vivo não têm play/pause, seek nem loop: estão sempre rodando. Se o
//! dispositivo cai (cabo, driver, rede NDI), a entrada mostra o erro e tenta
//! reabrir sozinha a cada poucos segundos.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gst::prelude::*;
use parking_lot::Mutex;
use sintonia_core::camera::CameraMode;
use sintonia_core::look::InputLook;
use sintonia_core::ndi::NdiQuality;
use sintonia_core::state::{InputInfo, InputKind, PlaybackState};
use sintonia_core::{FrameSlot, InputId, VideoFormat, VideoFrame};
use sintonia_mixer::SourceHandle;

use crate::branch::Branches;
use crate::browser::{BrowserLink, BrowserSpec, Fontes};
use crate::devices::DeviceHandle;
use crate::error::{MediaError, MediaResult};
use crate::util::make;

/// Intervalo entre tentativas de reabrir um dispositivo que caiu.
const RETRY_EVERY: Duration = Duration::from_secs(3);

/// Origem do vídeo de uma entrada ao vivo.
#[derive(Debug, Clone)]
pub enum LiveVideo {
    Device(DeviceHandle),
    /// Câmera (USB, virtual, captura genérica) no modo escolhido (tamanho,
    /// fps, formato); `None` = como o sistema abrir. O modo pode mudar com a
    /// entrada aberta ([`CaptureInput::set_camera_mode`]).
    Camera {
        device: DeviceHandle,
        mode: Option<CameraMode>,
    },
    /// Placa Blackmagic com formato do sinal (`mode`) e conexão escolhidos
    /// (nomes do `decklinkvideosrc`; vazio = automático).
    Card {
        device: DeviceHandle,
        mode: String,
        connection: String,
    },
    /// Barras de cor SMPTE (gerador de teste).
    ColorBars,
    /// Stream da rede pelo endereço (SRT, RTMP, RTSP, HLS/HTTP, UDP): `uridecodebin`.
    Url(String),
    /// Fonte NDI pelo nome ("MÁQUINA (Fonte)") e/ou IP:porta, sem passar pela lista.
    NdiName {
        name: String,
        address: String,
        quality: NdiQuality,
    },
    /// Fonte NDI da lista, recebida na qualidade escolhida (pode mudar com a
    /// entrada aberta: [`CaptureInput::set_ndi_quality`]).
    Ndi {
        device: DeviceHandle,
        quality: NdiQuality,
    },
    /// Tela do computador (monitor a partir de 0), com ou sem o ponteiro.
    Screen {
        monitor: u32,
        cursor: bool,
    },
    /// Página da web no navegador embutido (auxiliar em outro processo).
    Browser(BrowserSpec),
}

impl LiveVideo {
    /// Streams da rede seguem o relógio (HLS/HTTP não são "ao vivo" e tocariam
    /// acelerado); câmeras, placas e NDI entregam o mais rápido possível.
    fn syncs_to_clock(&self) -> bool {
        matches!(self, Self::Url(_))
    }
}

/// Origem do áudio de uma entrada ao vivo.
#[derive(Debug, Clone)]
pub enum LiveAudio {
    /// Áudio que vem com o vídeo (SDI/HDMI da Blackmagic, NDI).
    Embedded,
    /// Microfone, linha ou placa de som.
    Device(DeviceHandle),
    /// Tom de 1 kHz a −20 dBFS.
    Tone,
}

/// O que abrir.
#[derive(Debug, Clone)]
pub struct LiveSpec {
    pub kind: InputKind,
    pub title: String,
    /// Descrição do dispositivo para a interface ("Logitech C920 (Media Foundation)").
    pub device: Option<String>,
    pub video: Option<LiveVideo>,
    pub audio: Option<LiveAudio>,
}

#[derive(Debug)]
struct Shared {
    state: Arc<Mutex<PlaybackState>>,
    has_video: Arc<AtomicBool>,
    has_audio: Arc<AtomicBool>,
    stop: AtomicBool,
    /// Pedido para reabrir a fonte já (novo modo da câmera).
    reopen: AtomicBool,
    /// Câmera: o filtro com o modo pedido e o pad de saída da câmera (o que
    /// ela está mandando de fato).
    camera: Mutex<Option<CameraLink>>,
    /// NDI: o receptor e a qualidade pedida.
    ndi: Mutex<Option<(gst::Element, NdiQuality)>>,
    /// Stream pelo endereço: enquanto a entrada existir, o endereço (que pode
    /// ter senha ou chave) sai dos avisos do GStreamer no log.
    _url_in_use: Option<sintonia_core::redact::UrlInUse>,
    /// NDI: itens (quadros, áudio, metadados) que saíram do receptor; `None`
    /// se a entrada não for NDI. Fora do `Shared` (o pad guarda só o contador:
    /// sem ciclo entre o elemento e o `Shared`).
    ndi_items: Mutex<Option<Arc<AtomicU64>>>,
}

#[derive(Debug, Clone)]
struct CameraLink {
    filter: gst::Element,
    source_pad: gst::Pad,
    mode: Option<CameraMode>,
}

/// Uma entrada ao vivo com seu próprio pipeline GStreamer.
pub struct CaptureInput {
    id: InputId,
    title: String,
    kind: InputKind,
    device: Option<String>,
    pipeline: gst::Pipeline,
    handle: SourceHandle,
    thumbnail: Arc<FrameSlot>,
    shared: Arc<Shared>,
    bus_thread: Option<JoinHandle<()>>,
    /// Entrada Navegador: o processo do Chromium.
    browser: Option<BrowserLink>,
    /// Ramos de vídeo/áudio (para ler o formato que está chegando).
    branches: Arc<Branches>,
}

impl std::fmt::Debug for CaptureInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaptureInput")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl CaptureInput {
    /// Abre a fonte e já começa a rodar.
    pub fn open(spec: LiveSpec, format: VideoFormat) -> MediaResult<Self> {
        if spec.video.is_none() && spec.audio.is_none() {
            return Err(MediaError::Gst(
                "entrada ao vivo sem vídeo nem áudio".into(),
            ));
        }
        if spec.video.is_none() && matches!(spec.audio, Some(LiveAudio::Embedded)) {
            return Err(MediaError::Gst(
                "áudio embutido precisa de uma fonte de vídeo".into(),
            ));
        }
        let id = InputId::next();
        let pipeline = gst::Pipeline::with_name(&format!("live-{}", id.raw()));
        let handle = SourceHandle::new();
        let thumbnail = Arc::new(FrameSlot::new());
        let shared = Arc::new(Shared {
            state: Arc::new(Mutex::new(PlaybackState::Loading)),
            has_video: Arc::new(AtomicBool::new(false)),
            has_audio: Arc::new(AtomicBool::new(false)),
            stop: AtomicBool::new(false),
            reopen: AtomicBool::new(false),
            camera: Mutex::new(None),
            ndi: Mutex::new(None),
            ndi_items: Mutex::new(None),
            _url_in_use: match &spec.video {
                Some(LiveVideo::Url(url)) => sintonia_core::redact::url_in_use(url),
                _ => None,
            },
        });
        let branches = Arc::new(Branches {
            pipeline: pipeline.downgrade(),
            format,
            is_image: false,
            live: !spec.video.as_ref().is_some_and(LiveVideo::syncs_to_clock),
            want_video: spec.video.is_some(),
            want_audio: matches!(spec.audio, Some(LiveAudio::Embedded)),
            handle: handle.clone(),
            thumbnail: Arc::clone(&thumbnail),
            has_video: Arc::clone(&shared.has_video),
            has_audio: Arc::clone(&shared.has_audio),
            heads: Default::default(),
        });

        let fontes = match build(&pipeline, &spec, &branches, &shared) {
            Ok(f) => f,
            Err(e) => {
                let _ = pipeline.set_state(gst::State::Null);
                return Err(e);
            }
        };

        let bus = pipeline
            .bus()
            .ok_or_else(|| MediaError::Gst("pipeline sem bus".into()))?;
        if let Err(e) = pipeline.set_state(gst::State::Playing) {
            let found = first_error(&bus);
            let mut detail = found.clone().unwrap_or_else(|| e.to_string());
            // A placa não manda mensagem de erro quando a porta não abre.
            if spec.kind == InputKind::Blackmagic && found.is_none() {
                detail = "a porta da placa não abriu — ela pode estar em uso (outra entrada \
                          ou outro programa) ou configurada como saída no Blackmagic Desktop \
                          Video Setup"
                    .to_owned();
            }
            if let Some(LiveVideo::Url(url)) = &spec.video
                && !url.trim().is_empty()
            {
                detail = detail.replace(url.trim(), &spec.title);
            }
            let _ = pipeline.set_state(gst::State::Null);
            return Err(MediaError::Gst(format!("não foi possível abrir: {detail}")));
        }
        // Endereços de stream podem trazer a chave no caminho: as mensagens de erro
        // do GStreamer mostram o rótulo da entrada no lugar do endereço.
        let redact = match &spec.video {
            Some(LiveVideo::Url(url)) => Some((url.trim().to_owned(), spec.title.clone())),
            _ => None,
        };
        let bus_thread = {
            let pipeline = pipeline.downgrade();
            let shared = Arc::clone(&shared);
            let audio = handle.audio.clone();
            let name = spec.title.clone();
            thread::Builder::new()
                .name(format!("live-bus-{}", id.raw()))
                .spawn(move || bus_loop(&bus, &pipeline, &shared, &audio, &name, redact.as_ref()))
                .map_err(|e| MediaError::Gst(format!("thread do bus: {e}")))?
        };

        let browser = match (&spec.video, fontes) {
            (Some(LiveVideo::Browser(b)), Some(f)) => {
                match BrowserLink::start(b.clone(), f, Arc::clone(&shared.state), &spec.title) {
                    Ok(link) => Some(link),
                    Err(e) => {
                        shared.stop.store(true, Ordering::Release);
                        let _ = pipeline.set_state(gst::State::Null);
                        let _ = bus_thread.join();
                        return Err(e);
                    }
                }
            }
            _ => None,
        };

        tracing::info!(%id, title = %spec.title, kind = ?spec.kind, device = ?spec.device, "entrada ao vivo aberta");
        Ok(Self {
            id,
            title: spec.title,
            kind: spec.kind,
            device: spec.device,
            pipeline,
            handle,
            thumbnail,
            shared,
            bus_thread: Some(bus_thread),
            browser,
            branches,
        })
    }

    /// O que está chegando: "1920×1080 · 30 fps · MJPEG" (câmera: o que ela
    /// manda; outras fontes: o vídeo já decodificado). `None` sem sinal.
    pub fn signal(&self) -> Option<String> {
        let from_camera = self
            .shared
            .camera
            .lock()
            .as_ref()
            .and_then(|c| c.source_pad.current_caps());
        from_camera
            .or_else(|| self.branches.video_caps())
            .and_then(|caps| crate::camera::describe_caps(&caps))
    }

    /// Câmera: o modo pedido agora (`None` = como o sistema abriu).
    pub fn camera_mode(&self) -> Option<CameraMode> {
        self.shared.camera.lock().as_ref().and_then(|c| c.mode)
    }

    /// Câmera: troca o modo (tamanho, fps, formato) com a entrada aberta; a
    /// câmera reabre em seguida (fica alguns instantes sem imagem). Não
    /// bloqueia. `false` se a entrada não for uma câmera.
    pub fn set_camera_mode(&self, mode: Option<CameraMode>) -> bool {
        let mut guard = self.shared.camera.lock();
        let Some(link) = guard.as_mut() else {
            return false;
        };
        let caps = mode
            .as_ref()
            .map_or_else(gst::Caps::new_any, crate::camera::caps_for);
        link.filter.set_property("caps", &caps);
        link.mode = mode;
        drop(guard);
        *self.shared.state.lock() = PlaybackState::Loading;
        self.shared.reopen.store(true, Ordering::Release);
        true
    }

    /// NDI: a qualidade com que a fonte está sendo recebida (`None` se a
    /// entrada não for NDI).
    pub fn ndi_quality(&self) -> Option<NdiQuality> {
        self.shared.ndi.lock().as_ref().map(|(_, q)| *q)
    }

    /// NDI: troca a qualidade da recepção com a entrada aberta (ela reconecta
    /// em seguida, alguns instantes sem imagem). Não bloqueia. `false` se a
    /// entrada não for NDI.
    pub fn set_ndi_quality(&self, quality: NdiQuality) -> bool {
        let mut guard = self.shared.ndi.lock();
        let Some((src, current)) = guard.as_mut() else {
            return false;
        };
        if *current == quality {
            return true;
        }
        set_ndi_bandwidth(src, quality);
        *current = quality;
        drop(guard);
        *self.shared.state.lock() = PlaybackState::Loading;
        self.shared.reopen.store(true, Ordering::Release);
        true
    }

    /// Entrada Navegador: manda um comando (endereço, mouse, teclado…) para a
    /// página. Não bloqueia. `false` se não for uma entrada Navegador.
    pub fn browser_send(&self, comando: sintonia_core::navegador::Comando) -> bool {
        match &self.browser {
            Some(b) => {
                b.send(comando);
                true
            }
            None => false,
        }
    }

    /// Entrada Navegador: endereço, título e se está carregando.
    pub fn browser_state(&self) -> Option<sintonia_core::navegador::EstadoNavegador> {
        self.browser.as_ref().map(BrowserLink::state)
    }

    pub fn id(&self) -> InputId {
        self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn kind(&self) -> InputKind {
        self.kind
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
    }

    pub fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    pub fn source_handle(&self) -> SourceHandle {
        self.handle.clone()
    }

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

    /// Snapshot para a interface.
    pub fn info(&self, number: usize) -> InputInfo {
        let controls = &self.handle.controls;
        InputInfo {
            id: self.id,
            number,
            title: self.title.clone(),
            path: Default::default(),
            kind: self.kind,
            state: self.state(),
            position: None,
            duration: None,
            looping: false,
            has_audio: self.has_audio(),
            has_video: self.has_video(),
            volume: controls.volume.get(),
            gain_db: controls.gain_db(),
            channel_mode: controls.channel_mode(),
            muted: controls.is_muted(),
            audio_follow_video: controls.follows_video(),
            levels: controls.meter.levels(),
            device: self.device.clone(),
            audio_from: None,
            audio_users: Vec::new(),
            layers_audio: false,
            collapsed: false,
            mark_in: None,
            mark_out: None,
            category: None,
            click: sintonia_core::transition::ClickAction::Preview,
        }
    }
}

impl Drop for CaptureInput {
    fn drop(&mut self) {
        // Fecha o Chromium antes do pipeline (para de empurrar quadros).
        self.browser.take();
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.pipeline.set_state(gst::State::Null);
        if let Some(t) = self.bus_thread.take() {
            let _ = t.join();
        }
        tracing::info!(id = %self.id, "entrada ao vivo fechada");
    }
}

/// Itens que o receptor NDI guarda enquanto o resto do pipeline não pega.
/// A fila é uma só para vídeo **e** áudio (e metadados): com 3, um tranco de
/// rede ou do processador já jogava quadros fora ("Dropping old buffer") e a
/// imagem engasgava. 8 ≈ 4 quadros de vídeo + o som deles (~130 ms a 30 fps);
/// o padrão do plugin é 10 (1080p ≈ 40 MB por entrada quando o computador
/// está apertado).
const NDI_QUEUE: u32 = 8;

fn limit_ndi_queue(src: &gst::Element) {
    if src.find_property("max-queue-length").is_some() {
        src.set_property("max-queue-length", NDI_QUEUE);
    }
}

/// Qualidade pedida ao transmissor NDI (`bandwidth` do `ndisrc`: um número no
/// plugin atual, uma lista de nomes em versões antigas). Plugin sem a opção:
/// recebe como vier (avisa no log).
fn set_ndi_bandwidth(src: &gst::Element, quality: NdiQuality) {
    let Some(pspec) = src.find_property("bandwidth") else {
        tracing::warn!("este plugin NDI não escolhe a qualidade: recebe como vier");
        return;
    };
    if pspec.value_type() == i32::static_type() {
        src.set_property("bandwidth", quality.bandwidth());
    } else if let Err(e) = set_enum_nick(src, "bandwidth", quality.bandwidth_nick()) {
        tracing::warn!("qualidade do NDI não aplicada: {e}");
    }
}

/// O receptor NDI nunca desiste sozinho. O `ndisrc` dá EOS depois de
/// `connect-timeout` (10 s) sem conectar ou `timeout` (5 s) sem item novo, e
/// transmissores que só mandam quadro quando a imagem muda (a captura de tela
/// do NDI Tools com a tela parada) caíam e reconectavam a cada ~9 s. Com 0
/// (= sem limite, `ndisrc/receiver.rs`) a entrada segura a última imagem e o
/// SDK reconecta sozinho quando a fonte volta — como no vMix.
fn never_time_out(src: &gst::Element) {
    for name in ["timeout", "connect-timeout"] {
        if src.find_property(name).is_some() {
            src.set_property(name, 0u32);
        }
    }
}

/// Fonte da lista: conecta pelo **nome**. A lista traz também o IP:porta da
/// hora em que achou a fonte; se o transmissor reabrir em outra porta (o NDI
/// escolhe a porta ao abrir), o endereço velho nunca mais conecta, e pelo nome
/// o SDK acha a fonte de novo.
fn connect_by_name(src: &gst::Element) {
    if src.find_property("ndi-name").is_none() || src.find_property("url-address").is_none() {
        return;
    }
    let name = src.property::<Option<String>>("ndi-name");
    if name.is_some_and(|n| !n.trim().is_empty()) {
        src.set_property("url-address", None::<&str>);
    }
}

/// Sem nenhum item do receptor NDI por este tempo depois de abrir, a entrada
/// avisa "aguardando a fonte NDI" (sem reabrir: o receptor continua tentando).
const NDI_WAIT: Duration = Duration::from_secs(10);

/// Aviso de entrada NDI que ainda não recebeu nada.
const NDI_WAITING: &str = "aguardando a fonte NDI";

/// O que a espera do primeiro item NDI tem a dizer.
#[derive(Debug, PartialEq, Eq)]
enum NdiEvent {
    /// Passou [`NDI_WAIT`] sem nada: avisar.
    Waiting,
    /// Chegou o primeiro item depois do aviso: tirar o aviso.
    Arrived,
}

/// Espera do primeiro item depois que o pipeline NDI fica PLAYING (o contador
/// de itens volta a 0 a cada reabertura). Depois que algo chega, para de
/// vigiar: fonte que não muda (tela parada) não manda quadro e não é falha.
#[derive(Debug, Default)]
struct NdiWait {
    since: Option<Instant>,
    warned: bool,
}

impl NdiWait {
    fn start(&mut self, now: Instant) {
        self.since = Some(now);
        self.warned = false;
    }

    fn stop(&mut self) {
        self.since = None;
        self.warned = false;
    }

    /// `items`: itens recebidos desde que o pipeline abriu.
    fn tick(&mut self, now: Instant, items: u64) -> Option<NdiEvent> {
        let since = self.since?;
        if items > 0 {
            let warned = self.warned;
            self.stop();
            return warned.then_some(NdiEvent::Arrived);
        }
        if !self.warned && now.duration_since(since) >= NDI_WAIT {
            self.warned = true;
            return Some(NdiEvent::Waiting);
        }
        None
    }
}

/// Receptor NDI: fila curta, qualidade escolhida, sem desistir da fonte e o
/// demuxer que separa vídeo e áudio (ramos dinâmicos). O `src` já tem de estar
/// configurado (nome/IP).
fn attach_ndi(
    pipeline: &gst::Pipeline,
    src: &gst::Element,
    quality: NdiQuality,
    branches: &Arc<Branches>,
    shared: &Arc<Shared>,
) -> MediaResult<()> {
    limit_ndi_queue(src);
    set_ndi_bandwidth(src, quality);
    never_time_out(src);
    *shared.ndi.lock() = Some((src.clone(), quality));
    let items = Arc::new(AtomicU64::new(0));
    if let Some(pad) = src.static_pad("src") {
        let count = Arc::clone(&items);
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            count.fetch_add(1, Ordering::Relaxed);
            gst::PadProbeReturn::Ok
        });
    }
    *shared.ndi_items.lock() = Some(items);
    let demux = make("ndisrcdemux")?;
    pipeline.add_many([src, &demux])?;
    src.link(&demux)?;
    let b = Arc::clone(branches);
    let s = Arc::clone(shared);
    demux.connect_pad_added(move |_, pad| {
        if let Err(e) = b.on_pad_added(pad) {
            tracing::error!("falha ao montar ramo do NDI: {e}");
            *s.state.lock() = PlaybackState::Error(e.to_string());
        }
    });
    Ok(())
}

/// Monta as fontes e liga aos ramos comuns. Devolve os `appsrc` da entrada
/// Navegador (quem os alimenta é o [`BrowserLink`]).
fn build(
    pipeline: &gst::Pipeline,
    spec: &LiveSpec,
    branches: &Arc<Branches>,
    shared: &Arc<Shared>,
) -> MediaResult<Option<Fontes>> {
    let mut fontes = None;
    // Placa Blackmagic do vídeo: o áudio embutido tem de vir da mesma porta.
    let mut decklink: Option<DeckLinkPort> = None;

    match &spec.video {
        None => {}
        Some(LiveVideo::Url(uri)) => {
            let decoder = make("uridecodebin")?;
            decoder.set_property("uri", uri.trim());
            crate::util::limit_decoder_threads(&decoder);
            pipeline.add(&decoder)?;
            let b = Arc::clone(branches);
            let s = Arc::clone(shared);
            decoder.connect_pad_added(move |_, pad| {
                if let Err(e) = b.on_pad_added(pad) {
                    tracing::error!("falha ao montar ramo do stream: {e}");
                    *s.state.lock() = PlaybackState::Error(e.to_string());
                }
            });
        }
        Some(LiveVideo::NdiName {
            name,
            address,
            quality,
        }) => {
            let src = make("ndisrc")?;
            if !name.trim().is_empty() {
                src.set_property("ndi-name", name.trim());
            }
            if !address.trim().is_empty() {
                src.set_property("url-address", address.trim());
            }
            attach_ndi(pipeline, &src, *quality, branches, shared)?;
        }
        Some(LiveVideo::Ndi { device, quality }) => {
            let src = device
                .0
                .create_element(None)
                .map_err(|e| MediaError::Gst(format!("fonte NDI indisponível: {e}")))?;
            connect_by_name(&src);
            attach_ndi(pipeline, &src, *quality, branches, shared)?;
        }
        Some(LiveVideo::Screen { monitor, cursor }) => {
            let last = screen_source(pipeline, *monitor, *cursor)?;
            branches.attach_video(pipeline, &src_pad(&last)?)?;
        }
        Some(LiveVideo::Browser(b)) => {
            let f = Fontes::new(b, matches!(spec.audio, Some(LiveAudio::Embedded)));
            pipeline.add(&f.video)?;
            branches.attach_video(pipeline, &src_pad(f.video.upcast_ref())?)?;
            if let Some(a) = &f.audio {
                pipeline.add(a)?;
                branches.attach_audio(pipeline, &src_pad(a.upcast_ref())?)?;
            }
            fontes = Some(f);
        }
        Some(LiveVideo::ColorBars) => {
            let src = make("videotestsrc")?;
            src.set_property("is-live", true);
            src.set_property_from_str("pattern", "smpte");
            pipeline.add(&src)?;
            branches.attach_video(pipeline, &src_pad(&src)?)?;
        }
        Some(LiveVideo::Camera { device, mode }) => {
            let src = device
                .0
                .create_element(None)
                .map_err(|e| MediaError::Gst(format!("câmera indisponível: {e}")))?;
            // O filtro fica sempre (ANY no automático do sistema): assim o
            // modo pode mudar depois sem remontar o pipeline.
            let filter = make("capsfilter")?;
            let caps = mode
                .as_ref()
                .map_or_else(gst::Caps::new_any, crate::camera::caps_for);
            filter.set_property("caps", &caps);
            // Webcams costumam entregar MJPEG ou H.264: o decodebin resolve
            // (e só repassa quando já é vídeo cru).
            let decode = make("decodebin")?;
            crate::util::limit_decoder_threads(&decode);
            pipeline.add_many([&src, &filter, &decode])?;
            gst::Element::link_many([&src, &filter, &decode])?;
            // Blackmagic pela aba Câmera (Windows): HDYC → UYVY.
            crate::camera::rename_pixel_aliases(&src_pad(&filter)?);
            *shared.camera.lock() = Some(CameraLink {
                filter,
                source_pad: src_pad(&src)?,
                mode: *mode,
            });
            let b = Arc::clone(branches);
            let s = Arc::clone(shared);
            decode.connect_pad_added(move |_, pad| {
                if let Err(e) = b.on_pad_added(pad) {
                    tracing::error!("falha ao montar ramo da câmera: {e}");
                    *s.state.lock() = PlaybackState::Error(e.to_string());
                }
            });
        }
        Some(LiveVideo::Device(dev) | LiveVideo::Card { device: dev, .. }) => {
            let src = dev
                .0
                .create_element(None)
                .map_err(|e| MediaError::Gst(format!("dispositivo indisponível: {e}")))?;
            if let Some(LiveVideo::Card {
                mode, connection, ..
            }) = &spec.video
            {
                set_enum_nick(&src, "mode", mode)?;
                set_enum_nick(&src, "connection", connection)?;
            }
            let factory = src
                .factory()
                .map(|f| f.name().to_string())
                .unwrap_or_default();
            if factory == "ndisrc" {
                // NDI chega multiplexado: o demuxer separa vídeo e áudio.
                connect_by_name(&src);
                attach_ndi(pipeline, &src, NdiQuality::Alta, branches, shared)?;
            } else {
                pipeline.add(&src)?;
                if factory.starts_with("decklink") {
                    decklink = Some(DeckLinkPort::of(&src));
                } else {
                    crate::camera::rename_pixel_aliases(&src_pad(&src)?);
                }
                // Webcams costumam entregar MJPEG ou H.264: o decodebin resolve
                // (e só repassa quando já é vídeo cru).
                let downstream = make("decodebin")?;
                crate::util::limit_decoder_threads(&downstream);
                pipeline.add(&downstream)?;
                src.link(&downstream)?;
                let b = Arc::clone(branches);
                let s = Arc::clone(shared);
                downstream.connect_pad_added(move |_, pad| {
                    if let Err(e) = b.on_pad_added(pad) {
                        tracing::error!("falha ao montar ramo da entrada ao vivo: {e}");
                        *s.state.lock() = PlaybackState::Error(e.to_string());
                    }
                });
            }
        }
    }

    match &spec.audio {
        None => {}
        // NDI: vem pelo demuxer (ramo dinâmico acima).
        Some(LiveAudio::Embedded) => {
            if let Some(port) = decklink {
                let asrc = make("decklinkaudiosrc")?;
                port.apply(&asrc);
                pipeline.add(&asrc)?;
                branches.attach_audio(pipeline, &src_pad(&asrc)?)?;
            }
        }
        Some(LiveAudio::Device(dev)) => {
            let asrc = dev
                .0
                .create_element(None)
                .map_err(|e| MediaError::Gst(format!("dispositivo de áudio indisponível: {e}")))?;
            pipeline.add(&asrc)?;
            branches.attach_audio(pipeline, &src_pad(&asrc)?)?;
        }
        Some(LiveAudio::Tone) => {
            let asrc = make("audiotestsrc")?;
            asrc.set_property("is-live", true);
            asrc.set_property("freq", 1000.0f64);
            asrc.set_property("volume", 0.1f64);
            pipeline.add(&asrc)?;
            branches.attach_audio(pipeline, &src_pad(&asrc)?)?;
        }
    }
    Ok(fontes)
}

/// Fonte da tela do computador, por sistema. Devolve o último elemento (vídeo cru
/// na memória do sistema).
fn screen_source(
    pipeline: &gst::Pipeline,
    monitor: u32,
    cursor: bool,
) -> MediaResult<gst::Element> {
    let set_if = |e: &gst::Element, name: &str, value: gst::glib::Value| {
        if e.has_property(name) {
            e.set_property_from_value(name, &value);
        }
    };
    if cfg!(target_os = "windows") {
        // Captura por Direct3D 11 (Desktop Duplication): rápida, em tela cheia.
        let src = make("d3d11screencapturesrc")?;
        src.set_property("monitor-index", i32::try_from(monitor).unwrap_or(0));
        set_if(&src, "show-cursor", cursor.into());
        let download = make("d3d11download")?;
        pipeline.add_many([&src, &download])?;
        src.link(&download)?;
        Ok(download)
    } else if cfg!(target_os = "macos") {
        let src = make("avfvideosrc")?;
        src.set_property("capture-screen", true);
        set_if(&src, "capture-screen-cursor", cursor.into());
        set_if(
            &src,
            "device-index",
            i32::try_from(monitor).unwrap_or(0).into(),
        );
        pipeline.add(&src)?;
        Ok(src)
    } else {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var_os("DISPLAY").is_none() {
            return Err(MediaError::Gst(
                "captura de tela no Wayland ainda não é suportada; use uma sessão X11".into(),
            ));
        }
        // X11: a tela inteira (todos os monitores lado a lado).
        let src = make("ximagesrc")?;
        src.set_property("use-damage", false);
        set_if(&src, "show-pointer", cursor.into());
        pipeline.add(&src)?;
        Ok(src)
    }
}

/// Qual porta da placa Blackmagic um elemento usa. A lista de dispositivos do
/// GStreamer identifica cada porta pelo `persistent-id` (o `device-number` fica
/// em 0): copiar só o número fazia o áudio da 2ª porta em diante tentar abrir a
/// 1ª, já em uso ("Element failed to change its state").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DeckLinkPort {
    persistent_id: Option<i64>,
    number: i32,
}

impl DeckLinkPort {
    fn of(element: &gst::Element) -> Self {
        let persistent_id = element
            .has_property("persistent-id")
            .then(|| element.property::<i64>("persistent-id"))
            .filter(|id| *id >= 0);
        let number = if element.has_property("device-number") {
            element.property::<i32>("device-number")
        } else {
            0
        };
        Self {
            persistent_id,
            number,
        }
    }

    fn apply(&self, element: &gst::Element) {
        match self.persistent_id {
            Some(id) if element.has_property("persistent-id") => {
                element.set_property("persistent-id", id);
            }
            _ => element.set_property("device-number", self.number),
        }
    }
}

/// Põe a propriedade de enumeração `name` no valor de apelido `nick` (ex.:
/// `mode` = `1080i5994`). Vazio não mexe (fica o automático).
fn set_enum_nick(element: &gst::Element, name: &str, nick: &str) -> MediaResult<()> {
    let nick = nick.trim();
    if nick.is_empty() {
        return Ok(());
    }
    let Some(pspec) = element.find_property(name) else {
        return Err(MediaError::Gst(format!(
            "este aparelho não tem a opção \"{name}\""
        )));
    };
    let value = gst::glib::EnumClass::with_type(pspec.value_type())
        .and_then(|class| class.to_value_by_nick(nick))
        .ok_or_else(|| MediaError::Gst(format!("valor \"{nick}\" inválido para \"{name}\"")))?;
    element.set_property_from_value(name, &value);
    Ok(())
}

fn src_pad(element: &gst::Element) -> MediaResult<gst::Pad> {
    element
        .static_pad("src")
        .ok_or_else(|| MediaError::Gst("fonte sem pad 'src'".into()))
}

/// Primeira mensagem de erro pendente no bus (para explicar uma falha ao abrir).
fn first_error(bus: &gst::Bus) -> Option<String> {
    bus.timed_pop_filtered(
        gst::ClockTime::from_mseconds(200),
        &[gst::MessageType::Error],
    )
    .and_then(|msg| match msg.view() {
        gst::MessageView::Error(err) => Some(err.error().to_string()),
        _ => None,
    })
}

fn bus_loop(
    bus: &gst::Bus,
    pipeline: &gst::glib::WeakRef<gst::Pipeline>,
    shared: &Shared,
    audio: &sintonia_core::audio::SharedAudioRing,
    name: &str,
    redact: Option<&(String, String)>,
) {
    use gst::MessageView;

    let clean = |text: String| match redact {
        Some((url, label)) if !url.is_empty() => text.replace(url.as_str(), label),
        _ => text,
    };
    let ndi_items = shared.ndi_items.lock().clone();
    let ndi_count = || ndi_items.as_ref().map_or(0, |c| c.load(Ordering::Relaxed));
    let mut ndi_wait = NdiWait::default();
    let mut retry_at: Option<Instant> = None;
    while !shared.stop.load(Ordering::Acquire) {
        // Novo modo da câmera: reabre já (a mesma volta da reconexão).
        if shared.reopen.swap(false, Ordering::AcqRel) {
            retry_at = Some(Instant::now());
        }
        if let Some(at) = retry_at
            && Instant::now() >= at
        {
            retry_at = None;
            ndi_wait.stop();
            if let Some(p) = pipeline.upgrade() {
                tracing::info!(input = name, "tentando reabrir o dispositivo");
                audio.lock().clear();
                let _ = p.set_state(gst::State::Null);
                if let Some(c) = &ndi_items {
                    c.store(0, Ordering::Relaxed);
                }
                if let Err(e) = p.set_state(gst::State::Playing) {
                    tracing::warn!(input = name, "reabertura falhou: {e}");
                    retry_at = Some(Instant::now() + RETRY_EVERY);
                }
            }
        }
        match ndi_wait.tick(Instant::now(), ndi_count()) {
            Some(NdiEvent::Waiting) => {
                tracing::warn!(
                    input = name,
                    "nada chegou da fonte NDI em {} s; o receptor continua tentando",
                    NDI_WAIT.as_secs()
                );
                let mut st = shared.state.lock();
                if matches!(*st, PlaybackState::Playing | PlaybackState::Loading) {
                    *st = PlaybackState::Error(NDI_WAITING.into());
                }
            }
            Some(NdiEvent::Arrived) => {
                tracing::info!(input = name, "a fonte NDI chegou");
                let mut st = shared.state.lock();
                if matches!(&*st, PlaybackState::Error(e) if e == NDI_WAITING) {
                    *st = PlaybackState::Playing;
                }
            }
            None => {}
        }
        let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(100)) else {
            continue;
        };
        let Some(pipeline) = pipeline.upgrade() else {
            break;
        };
        match msg.view() {
            MessageView::Error(err) => {
                let text = clean(err.error().to_string());
                let detalhe = err.debug().map(|d| clean(d.to_string()));
                tracing::error!(input = name, ?detalhe, "erro na entrada ao vivo: {text}");
                *shared.state.lock() = PlaybackState::Error(text);
                retry_at.get_or_insert(Instant::now() + RETRY_EVERY);
            }
            MessageView::Eos(_) => {
                // Fonte ao vivo não termina: EOS = dispositivo/fonte saiu.
                tracing::warn!(input = name, "a fonte terminou (sinal perdido); reabrindo");
                *shared.state.lock() = PlaybackState::Error("sinal perdido".into());
                retry_at.get_or_insert(Instant::now() + RETRY_EVERY);
            }
            MessageView::StateChanged(sc)
                if msg.src() == Some(pipeline.upcast_ref::<gst::Object>())
                    && sc.current() == gst::State::Playing =>
            {
                *shared.state.lock() = PlaybackState::Playing;
                if ndi_items.is_some() {
                    ndi_wait.start(Instant::now());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fonte NDI que não manda nada: avisa uma vez depois de `NDI_WAIT` e tira
    /// o aviso quando chega o primeiro item. Depois disso não vigia mais (tela
    /// parada não manda quadro e não é falha).
    #[test]
    fn ndi_wait_warns_once_and_clears_when_something_arrives() {
        let t0 = Instant::now();
        let mut w = NdiWait::default();
        assert_eq!(w.tick(t0 + NDI_WAIT * 2, 0), None, "sem PLAYING, não vigia");
        w.start(t0);
        assert_eq!(w.tick(t0 + NDI_WAIT / 2, 0), None);
        assert_eq!(w.tick(t0 + NDI_WAIT, 0), Some(NdiEvent::Waiting));
        assert_eq!(w.tick(t0 + NDI_WAIT * 3, 0), None, "avisa uma vez só");
        assert_eq!(w.tick(t0 + NDI_WAIT * 4, 1), Some(NdiEvent::Arrived));
        assert_eq!(
            w.tick(t0 + NDI_WAIT * 9, 1),
            None,
            "depois de chegar, não vigia"
        );

        // Chegou antes do prazo: nenhum aviso.
        w.start(t0);
        assert_eq!(w.tick(t0 + Duration::from_millis(300), 2), None);
        assert_eq!(w.tick(t0 + NDI_WAIT * 2, 2), None);
    }

    /// O receptor NDI nunca dá EOS por falta de quadro e a fonte da lista
    /// conecta pelo nome (sem o IP:porta da hora em que foi achada).
    #[test]
    fn ndi_receiver_never_gives_up_and_connects_by_name() {
        if crate::init().is_err() || gst::ElementFactory::find("ndisrc").is_none() {
            return; // sem o plugin NDI nesta máquina
        }
        let src = make("ndisrc").expect("ndisrc");
        src.set_property("ndi-name", "MAQUINA (Fonte)");
        src.set_property("url-address", "192.168.0.10:5961");
        never_time_out(&src);
        connect_by_name(&src);
        assert_eq!(src.property::<u32>("timeout"), 0);
        assert_eq!(src.property::<u32>("connect-timeout"), 0);
        assert_eq!(src.property::<Option<String>>("url-address"), None);

        // Só o endereço (digitado): fica o endereço.
        let src = make("ndisrc").expect("ndisrc");
        src.set_property("url-address", "192.168.0.10:5961");
        connect_by_name(&src);
        assert_eq!(
            src.property::<Option<String>>("url-address").as_deref(),
            Some("192.168.0.10:5961")
        );
    }

    /// O áudio embutido abre a mesma porta da placa que o vídeo (a 2ª, 3ª e 4ª
    /// portas da DeckLink Duo não abriam: o áudio ia para a 1ª).
    #[test]
    fn card_format_is_set_by_name_and_wrong_names_are_refused() {
        if crate::init().is_err() {
            return;
        }
        // videotestsrc tem uma propriedade de enumeração (pattern) como a da placa.
        let src = make("videotestsrc").expect("videotestsrc");
        assert!(set_enum_nick(&src, "pattern", "smpte").is_ok());
        assert!(
            set_enum_nick(&src, "pattern", "").is_ok(),
            "vazio = automático"
        );
        assert!(set_enum_nick(&src, "pattern", "nao-existe").is_err());
        assert!(
            set_enum_nick(&src, "mode", "1080i5994").is_err(),
            "sem a opção"
        );
    }

    #[test]
    fn decklink_audio_uses_the_same_port_as_video() {
        if crate::init().is_err() || gst::ElementFactory::find("decklinkvideosrc").is_none() {
            return; // sem o plugin DeckLink nesta máquina
        }
        let video = make("decklinkvideosrc").expect("vídeo");
        let audio = make("decklinkaudiosrc").expect("áudio");
        // Como a lista de dispositivos cria a 3ª porta: persistent-id, número 0.
        video.set_property("persistent-id", 3_000_000_123i64);
        let port = DeckLinkPort::of(&video);
        port.apply(&audio);
        assert_eq!(audio.property::<i64>("persistent-id"), 3_000_000_123);

        // Sem persistent-id: vale o número.
        let video = make("decklinkvideosrc").expect("vídeo");
        let audio = make("decklinkaudiosrc").expect("áudio");
        video.set_property("device-number", 2i32);
        DeckLinkPort::of(&video).apply(&audio);
        assert_eq!(audio.property::<i32>("device-number"), 2);
        assert_eq!(audio.property::<i64>("persistent-id"), -1);
    }
}
