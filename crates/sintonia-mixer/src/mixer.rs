//! Thread do mixer e sua API de controle.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use sintonia_core::audio::{LevelMeter, peak_levels};
use sintonia_core::loudness::{LoudnessConfig, LoudnessMode, LoudnessStatus};
use sintonia_core::overlay::OVERLAY_CHANNELS;
use sintonia_core::state::{MixerStats, MixerStatus, OverlayLayerStatus, TransitionStatus};
use sintonia_core::{
    AUDIO_FORMAT, FrameSlot, InputId, TransitionConfig, TransitionKind, VideoFormat, VideoFrame,
    YuvFormat,
};

use crate::compositor::{
    BaseJob, Compositor, CompositorInfo, CpuCompositor, FrameJob, FrameOutput, LayerJob, render_cpu,
};
use crate::loudness::{self, LoudnessProcessor};
use crate::sink::{ProgramSink, ProgramTick, SinkId};
use crate::source::SourceHandle;

/// Erros do mixer.
#[derive(Debug, thiserror::Error)]
pub enum MixerError {
    #[error("formato de vídeo inválido: {0}")]
    InvalidFormat(String),
    #[error("falha ao iniciar a thread do mixer: {0}")]
    Thread(#[source] std::io::Error),
}

/// Eventos emitidos pelo mixer (consumidos pela engine para auto play/pause).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MixerEvent {
    /// Uma transição começou: `to` vai entrar no Program.
    TransitionStarted {
        from: Option<InputId>,
        to: Option<InputId>,
    },
    /// O Program mudou (fim de transição ou corte).
    ProgramChanged {
        previous: Option<InputId>,
        current: Option<InputId>,
    },
    /// Uma entrada entrou numa camada de overlay do Output (títulos animam a
    /// entrada; vídeos começam a tocar).
    OverlayStarted { channel: usize, input: InputId },
    /// Uma entrada terminou de sair de uma camada de overlay (ou foi trocada
    /// por outra na mesma camada).
    OverlayEnded { channel: usize, input: InputId },
}

#[derive(Debug, Clone, Copy)]
enum Driver {
    Auto { start: Instant, duration: Duration },
    Manual { position: f32 },
}

#[derive(Debug, Clone, Copy)]
struct ActiveTransition {
    kind: TransitionKind,
    from: Option<InputId>,
    to: Option<InputId>,
    driver: Driver,
}

impl ActiveTransition {
    fn progress(&self, now: Instant) -> f32 {
        match self.driver {
            Driver::Auto { start, duration } => {
                if duration.is_zero() {
                    1.0
                } else {
                    (now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32())
                        .min(1.0)
                }
            }
            Driver::Manual { position } => position,
        }
    }

    fn is_manual(&self) -> bool {
        matches!(self.driver, Driver::Manual { .. })
    }
}

/// Todas as camadas de overlay (máscara das saídas): bit 0 = camada 1.
pub const ALL_OVERLAYS: u8 = (1 << OVERLAY_CHANNELS) - 1;

/// Uma camada de overlay (como no vMix): a entrada no Output, com o efeito da
/// camada, e a entrada só no Preview (clique direito no botão 1–4).
#[derive(Debug, Clone)]
struct OverlayChannel {
    input: Option<InputId>,
    on: bool,
    level: f32,
    effect: TransitionConfig,
    since: Instant,
    preview: Option<InputId>,
}

impl Default for OverlayChannel {
    fn default() -> Self {
        Self {
            input: None,
            on: false,
            level: 0.0,
            effect: TransitionConfig::new(TransitionKind::Fade, 500),
            since: Instant::now(),
            preview: None,
        }
    }
}

impl OverlayChannel {
    fn status(&self) -> OverlayLayerStatus {
        OverlayLayerStatus {
            input: self.input,
            level: self.level,
            leaving: self.input.is_some() && !self.on,
            preview: self.preview,
            on_air_secs: if self.input.is_some() {
                self.since.elapsed().as_secs()
            } else {
                0
            },
            locked: false,
        }
    }

    fn instant(&self) -> bool {
        self.effect.kind == TransitionKind::Cut || self.effect.duration_ms == 0
    }

    /// Avança o efeito; ao terminar de sair a camada fica vazia.
    fn step(&mut self, frame: Duration) {
        let step = if self.instant() {
            1.0
        } else {
            frame.as_secs_f32() / self.effect.duration().as_secs_f32()
        };
        self.level = if self.on {
            (self.level + step).min(1.0)
        } else {
            (self.level - step).max(0.0)
        };
        if !self.on && self.level <= 0.0 {
            self.input = None;
        }
    }

    /// Coloca `id` no ar (troca o que houver). Retorna `false` se já estava.
    fn bring_in(&mut self, id: InputId) -> bool {
        if self.input == Some(id) && self.on {
            return false;
        }
        if self.input != Some(id) {
            self.level = 0.0;
            self.since = Instant::now();
        }
        self.input = Some(id);
        self.on = true;
        if self.preview == Some(id) {
            self.preview = None;
        }
        true
    }

    fn take_out(&mut self) {
        self.on = false;
        if self.instant() {
            self.input = None;
            self.level = 0.0;
        }
    }
}

struct State {
    sources: HashMap<InputId, SourceHandle>,
    overlays: [OverlayChannel; OVERLAY_CHANNELS],
    preview: Option<InputId>,
    program: Option<InputId>,
    transition: Option<ActiveTransition>,
    ftb_target: bool,
    ftb_level: f32,
    ftb_duration: Duration,
    master_volume: f32,
    master_muted: bool,
    loudness: LoudnessConfig,
    loudness_reset: bool,
    /// Saídas do Program e as camadas de overlay que cada uma recebe (bit 0 = camada 1).
    sinks: Vec<(SinkId, Arc<dyn ProgramSink>, u8)>,
    /// Saídas de uma entrada só (MultiCorder): quadro e áudio crus dela.
    input_sinks: Vec<(SinkId, InputId, Arc<dyn ProgramSink>)>,
    next_sink_id: SinkId,
    /// Entradas que usam o áudio de outra (câmera → microfone). Várias podem
    /// usar o mesmo áudio.
    audio_links: HashMap<InputId, InputId>,
    /// Entradas que levam ao ar o som de outras (título com câmeras nas
    /// camadas Entrada): enquanto a chave está no ar, esses sons também estão.
    audio_carry: HashMap<InputId, Vec<InputId>>,
}

struct Shared {
    format: VideoFormat,
    state: Mutex<State>,
    preview_out: FrameSlot,
    program_out: FrameSlot,
    /// Alguém leu o Preview/Program há pouco (ver [`Mixer::preview_frame`]).
    preview_wanted: Wanted,
    program_wanted: Wanted,
    /// Quadros do Program entregues de verdade (lidos da placa, não o último
    /// repetido): a foto espera um desses.
    program_fresh: AtomicU64,
    stats: Mutex<MixerStats>,
    master_meter: LevelMeter,
    loudness_status: Mutex<LoudnessStatus>,
    running: AtomicBool,
    events: Sender<MixerEvent>,
    /// Compositor pedido pela engine; a thread do mixer pega no próximo quadro.
    compositor_next: Mutex<Option<Box<dyn Compositor>>>,
    /// Quem está desenhando agora, para a tela.
    compositor_info: Mutex<CompositorInfo>,
}

impl Shared {
    fn emit(&self, event: MixerEvent) {
        // Sem receptor (ex.: em testes) o evento é simplesmente descartado.
        let _ = self.events.try_send(event);
    }

    /// Conclui a transição: `to` vai para o Program e o Program anterior
    /// volta para o Preview (comportamento "swap" do vMix).
    fn complete_transition(&self, state: &mut State, tr: ActiveTransition) {
        state.transition = None;
        let previous = state.program;
        state.program = tr.to;
        state.preview = tr.from;
        self.emit(MixerEvent::ProgramChanged {
            previous,
            current: state.program,
        });
        // Overlays que estavam só no Preview vão para o Output com a transição.
        for (i, ch) in state.overlays.iter_mut().enumerate() {
            let Some(id) = ch.preview.take() else {
                continue;
            };
            let previous = ch.input.filter(|p| *p != id);
            if ch.bring_in(id) {
                if let Some(old) = previous {
                    self.emit(MixerEvent::OverlayEnded {
                        channel: i,
                        input: old,
                    });
                }
                self.emit(MixerEvent::OverlayStarted {
                    channel: i,
                    input: id,
                });
            }
        }
    }
}

/// Mixer Preview/Program em tempo real.
///
/// Todas as operações são thread-safe e não bloqueiam a renderização por mais
/// que alguns microssegundos.
pub struct Mixer {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    events_rx: Receiver<MixerEvent>,
}

impl fmt::Debug for Mixer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mixer")
            .field("format", &self.shared.format)
            .finish_non_exhaustive()
    }
}

impl Mixer {
    /// Cria o mixer e inicia a thread de renderização.
    pub fn start(format: VideoFormat) -> Result<Self, MixerError> {
        format
            .validate()
            .map_err(|e| MixerError::InvalidFormat(e.to_string()))?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Arc::new(Shared {
            format,
            state: Mutex::new(State {
                sources: HashMap::new(),
                overlays: Default::default(),
                preview: None,
                program: None,
                transition: None,
                ftb_target: false,
                ftb_level: 0.0,
                ftb_duration: Duration::from_secs(1),
                master_volume: 1.0,
                master_muted: false,
                // Até a engine aplicar as configurações, só mede.
                loudness: LoudnessConfig {
                    mode: LoudnessMode::Measure,
                    ..LoudnessConfig::default()
                },
                loudness_reset: false,
                sinks: Vec::new(),
                input_sinks: Vec::new(),
                next_sink_id: 1,
                audio_links: HashMap::new(),
                audio_carry: HashMap::new(),
            }),
            preview_out: FrameSlot::new(),
            program_out: FrameSlot::new(),
            preview_wanted: Wanted::new(),
            program_wanted: Wanted::new(),
            program_fresh: AtomicU64::new(0),
            stats: Mutex::new(MixerStats::default()),
            master_meter: LevelMeter::default(),
            loudness_status: Mutex::new(LoudnessStatus::default()),
            running: AtomicBool::new(true),
            events: tx,
            compositor_next: Mutex::new(None),
            compositor_info: Mutex::new(CompositorInfo {
                label: CpuCompositor.label(),
                on_gpu: false,
                failure: None,
            }),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("sintonia-mixer".into())
            .spawn(move || render_loop(&thread_shared))
            .map_err(MixerError::Thread)?;
        tracing::info!(format = %format.label(), "mixer iniciado");
        Ok(Self {
            shared,
            thread: Some(thread),
            events_rx: rx,
        })
    }

    /// Troca quem desenha os quadros: a placa de vídeo (aberta pela engine)
    /// ou, com `None`, o processador. Vale a partir do próximo quadro.
    pub fn set_compositor(&self, compositor: Option<Box<dyn Compositor>>) {
        let compositor = compositor.unwrap_or_else(|| Box::new(CpuCompositor));
        *self.shared.compositor_next.lock() = Some(compositor);
    }

    /// Quem está desenhando os quadros agora.
    pub fn compositor(&self) -> CompositorInfo {
        self.shared.compositor_info.lock().clone()
    }

    /// Formato de vídeo do projeto.
    pub fn format(&self) -> VideoFormat {
        self.shared.format
    }

    /// Canal de eventos (pode ser clonado e consumido em outra thread).
    pub fn events(&self) -> Receiver<MixerEvent> {
        self.events_rx.clone()
    }

    // ----------------------------------------------------------------- fontes

    pub fn add_source(&self, id: InputId, handle: SourceHandle) {
        let on_gpu = self.shared.compositor_info.lock().on_gpu;
        handle.on_gpu.store(on_gpu, Ordering::Release);
        self.shared.state.lock().sources.insert(id, handle);
    }

    /// A entrada `id` passa a usar o áudio da entrada `from` (`None`: o próprio).
    ///
    /// Várias entradas podem usar o mesmo áudio (3 câmeras e 1 microfone): ele
    /// sai uma vez só, com o volume, o mudo e o medidor de `from`, e fica no ar
    /// enquanto qualquer uma delas (ou a própria `from`) estiver no ar. Trocar
    /// entre essas câmeras, por corte ou transição, não corta nem abaixa o som.
    /// O áudio próprio de `id` (se tiver) deixa de sair.
    pub fn set_audio_link(&self, id: InputId, from: Option<InputId>) {
        let mut st = self.shared.state.lock();
        match from {
            Some(from) if from != id => {
                st.audio_links.insert(id, from);
            }
            _ => {
                st.audio_links.remove(&id);
            }
        }
    }

    /// A entrada `id` leva ao ar o som de `carried` enquanto ela estiver no
    /// ar (título com câmeras nas camadas Entrada). Cada som continua no canal
    /// da própria entrada — volume, mudo e medidor dela — e sai uma vez só,
    /// mesmo que a câmera também esteja no ar sozinha. Lista vazia desliga.
    pub fn set_audio_carry(&self, id: InputId, carried: Vec<InputId>) {
        let mut st = self.shared.state.lock();
        if carried.is_empty() {
            st.audio_carry.remove(&id);
        } else if st.audio_carry.get(&id) != Some(&carried) {
            st.audio_carry.insert(id, carried);
        }
    }

    /// Remove uma fonte. Se ela estiver no Preview/Program, eles ficam vazios.
    pub fn remove_source(&self, id: InputId) {
        let mut st = self.shared.state.lock();
        st.sources.remove(&id);
        st.audio_links
            .retain(|user, from| *user != id && *from != id);
        st.audio_carry.remove(&id);
        for carried in st.audio_carry.values_mut() {
            carried.retain(|c| *c != id);
        }
        for ch in &mut st.overlays {
            if ch.input == Some(id) {
                ch.input = None;
                ch.on = false;
                ch.level = 0.0;
            }
            if ch.preview == Some(id) {
                ch.preview = None;
            }
        }
        if st.preview == Some(id) {
            st.preview = None;
        }
        if st.program == Some(id) {
            let previous = st.program.take();
            self.shared.emit(MixerEvent::ProgramChanged {
                previous,
                current: None,
            });
        }
        if let Some(tr) = st.transition
            && (tr.from == Some(id) || tr.to == Some(id))
        {
            st.transition = None;
        }
    }

    // --------------------------------------------------------- preview/program

    pub fn set_preview(&self, id: Option<InputId>) {
        self.shared.state.lock().preview = id;
    }

    pub fn preview(&self) -> Option<InputId> {
        self.shared.state.lock().preview
    }

    pub fn program(&self) -> Option<InputId> {
        self.shared.state.lock().program
    }

    /// Corte seco do Preview para o Program (troca os dois).
    pub fn cut(&self) {
        let mut st = self.shared.state.lock();
        let tr = st.transition.take().unwrap_or(ActiveTransition {
            kind: TransitionKind::Cut,
            from: st.program,
            to: st.preview,
            driver: Driver::Manual { position: 1.0 },
        });
        self.shared.emit(MixerEvent::TransitionStarted {
            from: tr.from,
            to: tr.to,
        });
        self.shared.complete_transition(&mut st, tr);
    }

    /// Inicia uma transição automática do Preview para o Program.
    /// Ignorada se já houver uma transição em andamento.
    pub fn transition(&self, config: TransitionConfig) {
        if config.kind == TransitionKind::Cut || config.duration_ms == 0 {
            self.cut();
            return;
        }
        let mut st = self.shared.state.lock();
        if st.transition.is_some() {
            return;
        }
        let tr = ActiveTransition {
            kind: config.kind,
            from: st.program,
            to: st.preview,
            driver: Driver::Auto {
                start: Instant::now(),
                duration: config.duration(),
            },
        };
        st.transition = Some(tr);
        self.shared.emit(MixerEvent::TransitionStarted {
            from: tr.from,
            to: tr.to,
        });
    }

    /// Coloca `id` no Preview e faz a transição para o Program ("Quick Play" da entrada).
    pub fn transition_input(&self, id: InputId, config: TransitionConfig) {
        {
            let mut st = self.shared.state.lock();
            if st.transition.is_some() {
                return;
            }
            st.preview = Some(id);
        }
        self.transition(config);
    }

    /// Corta `id` direto para o Program sem alterar o Preview (botão "Cut" da entrada).
    pub fn cut_input(&self, id: InputId) {
        let mut st = self.shared.state.lock();
        st.transition = None;
        let previous = st.program;
        if previous == Some(id) {
            return;
        }
        self.shared.emit(MixerEvent::TransitionStarted {
            from: previous,
            to: Some(id),
        });
        st.program = Some(id);
        self.shared.emit(MixerEvent::ProgramChanged {
            previous,
            current: Some(id),
        });
    }

    /// Controla a transição manualmente pela T-bar (`position` de 0.0 a 1.0).
    ///
    /// - Ao sair de 0 inicia a transição `kind`;
    /// - ao chegar em 1 conclui (troca Preview/Program);
    /// - ao voltar para 0 cancela.
    pub fn set_tbar(&self, position: f32, kind: TransitionKind) {
        let position = position.clamp(0.0, 1.0);
        let mut st = self.shared.state.lock();
        match st.transition {
            Some(tr) if !tr.is_manual() => {}
            Some(mut tr) => {
                if position <= 0.0 {
                    st.transition = None;
                } else if position >= 1.0 {
                    self.shared.complete_transition(&mut st, tr);
                } else {
                    tr.driver = Driver::Manual { position };
                    st.transition = Some(tr);
                }
            }
            None if position > 0.0 => {
                let tr = ActiveTransition {
                    kind,
                    from: st.program,
                    to: st.preview,
                    driver: Driver::Manual { position },
                };
                self.shared.emit(MixerEvent::TransitionStarted {
                    from: tr.from,
                    to: tr.to,
                });
                if position >= 1.0 {
                    self.shared.complete_transition(&mut st, tr);
                } else {
                    st.transition = Some(tr);
                }
            }
            None => {}
        }
    }

    /// Liga/desliga o Fade To Black (FTB).
    pub fn toggle_fade_to_black(&self, duration: Duration) {
        let mut st = self.shared.state.lock();
        st.ftb_target = !st.ftb_target;
        st.ftb_duration = duration;
    }

    /// Volume do master (linear).
    /// Silencia/libera o master (stream, gravação e monitor).
    pub fn set_master_muted(&self, muted: bool) {
        self.shared.state.lock().master_muted = muted;
    }

    /// Padrão/modo de loudness do master.
    pub fn set_loudness(&self, config: LoudnessConfig) {
        self.shared.state.lock().loudness = config;
    }

    /// Zera a medição integrada (LUFS I, LRA e pico real).
    pub fn reset_loudness(&self) {
        self.shared.state.lock().loudness_reset = true;
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.shared.state.lock().master_volume = volume.clamp(0.0, 2.0);
    }

    // --------------------------------------------------------------- overlays

    /// Efeito da camada `channel` (0 a 3): usado ao entrar e, ao contrário, ao sair.
    pub fn set_overlay_effect(&self, channel: usize, effect: TransitionConfig) {
        if let Some(ch) = self.shared.state.lock().overlays.get_mut(channel) {
            ch.effect = effect;
        }
    }

    /// Coloca a entrada `id` na camada `channel` do Output (troca o que houver).
    pub fn overlay_in(&self, channel: usize, id: InputId) {
        let mut st = self.shared.state.lock();
        if !st.sources.contains_key(&id) {
            return;
        }
        if let Some(ch) = st.overlays.get_mut(channel) {
            let previous = ch.input.filter(|p| *p != id);
            if ch.bring_in(id) {
                if let Some(old) = previous {
                    self.shared.emit(MixerEvent::OverlayEnded {
                        channel,
                        input: old,
                    });
                }
                self.shared
                    .emit(MixerEvent::OverlayStarted { channel, input: id });
            }
        }
    }

    /// Tira a camada do ar com o efeito ao contrário.
    pub fn overlay_out(&self, channel: usize) {
        if let Some(ch) = self.shared.state.lock().overlays.get_mut(channel) {
            let input = ch.input;
            ch.take_out();
            // Efeito Cut: saiu na hora.
            if let (Some(input), None) = (input, ch.input) {
                self.shared
                    .emit(MixerEvent::OverlayEnded { channel, input });
            }
        }
    }

    /// Botão 1–4 (clique esquerdo): entra no Output ou, se já está, sai.
    pub fn overlay_toggle(&self, channel: usize, id: InputId) {
        let on_air = self
            .shared
            .state
            .lock()
            .overlays
            .get(channel)
            .is_some_and(|ch| ch.input == Some(id) && ch.on);
        if on_air {
            self.overlay_out(channel);
        } else {
            self.overlay_in(channel, id);
        }
    }

    /// Botão 1–4 (clique direito): mostra a entrada nesta camada só no Preview
    /// (ou tira de lá). Entra no Output na próxima transição.
    pub fn overlay_preview_toggle(&self, channel: usize, id: InputId) {
        let mut st = self.shared.state.lock();
        if !st.sources.contains_key(&id) {
            return;
        }
        if let Some(ch) = st.overlays.get_mut(channel) {
            ch.preview = if ch.preview == Some(id) {
                None
            } else {
                Some(id)
            };
        }
    }

    /// Estado das camadas de overlay.
    pub fn overlays(&self) -> [OverlayLayerStatus; OVERLAY_CHANNELS] {
        self.shared
            .state
            .lock()
            .overlays
            .each_ref()
            .map(OverlayChannel::status)
    }

    // ----------------------------------------------------------------- saídas

    /// Registra uma saída que passará a receber cada quadro do Program (com
    /// todas as camadas de overlay).
    pub fn add_sink(&self, sink: Arc<dyn ProgramSink>) -> SinkId {
        self.add_sink_with_overlays(sink, ALL_OVERLAYS)
    }

    /// Como `add_sink`, mas só com as camadas de overlay marcadas em `overlays`
    /// (bit 0 = camada 1 ... bit 3 = camada 4). Ex.: gravação limpa, sem o "AO
    /// VIVO" que vai só para a transmissão.
    pub fn add_sink_with_overlays(&self, sink: Arc<dyn ProgramSink>, overlays: u8) -> SinkId {
        let mut st = self.shared.state.lock();
        let id = st.next_sink_id;
        st.next_sink_id += 1;
        st.sinks.push((id, sink, overlays & ALL_OVERLAYS));
        id
    }

    /// Troca as camadas de overlay que uma saída recebe (vale no próximo quadro).
    pub fn set_sink_overlays(&self, id: SinkId, overlays: u8) {
        if let Some(s) = self
            .shared
            .state
            .lock()
            .sinks
            .iter_mut()
            .find(|(sid, _, _)| *sid == id)
        {
            s.2 = overlays & ALL_OVERLAYS;
        }
    }

    /// Registra uma saída que recebe só a entrada `input`, crua (sem transições,
    /// overlays nem volume): o quadro mais recente dela e o áudio dela (MultiCorder).
    pub fn add_input_sink(&self, input: InputId, sink: Arc<dyn ProgramSink>) -> SinkId {
        let mut st = self.shared.state.lock();
        let id = st.next_sink_id;
        st.next_sink_id += 1;
        st.input_sinks.push((id, input, sink));
        id
    }

    /// Remove uma saída (do Program ou de uma entrada). Não espera o mixer: o
    /// quadro que já estava sendo montado ainda pode chegar nela (no máximo um).
    pub fn remove_sink(&self, id: SinkId) {
        let mut st = self.shared.state.lock();
        st.sinks.retain(|(sid, _, _)| *sid != id);
        st.input_sinks.retain(|(sid, _, _)| *sid != id);
    }

    // ------------------------------------------------------------- leitura UI

    /// Quadro atual do Preview (com número de sequência).
    ///
    /// Com o mixer na placa e a janela mostrando direto dela, o Preview só
    /// volta para a memória enquanto alguém chama isto (pelo menos uma vez
    /// por segundo): a primeira chamada depois de um tempo pode trazer um
    /// quadro antigo. Para um quadro certo agora, veja [`Self::program_snapshot`].
    pub fn preview_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.shared.preview_wanted.touch();
        self.shared.preview_out.latest_with_seq()
    }

    /// Quadro atual do Program (com número de sequência). Como em
    /// [`Self::preview_frame`].
    pub fn program_frame(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.shared.program_wanted.touch();
        self.shared.program_out.latest_with_seq()
    }

    /// O Program de agora, esperando (até `timeout`) um quadro lido de
    /// verdade. Para a foto e quem mais precise do quadro certo: **espera**,
    /// nunca na thread da interface.
    pub fn program_snapshot(&self, timeout: Duration) -> Option<Arc<VideoFrame>> {
        self.shared.program_wanted.touch();
        let seen = self.shared.program_fresh.load(Ordering::Acquire);
        let until = Instant::now() + timeout;
        while self.shared.program_fresh.load(Ordering::Acquire) == seen
            && Instant::now() < until
            && self.shared.running.load(Ordering::Acquire)
        {
            self.shared.program_wanted.touch();
            thread::sleep(Duration::from_millis(5));
        }
        self.shared.program_out.latest_with_seq().map(|(_, f)| f)
    }

    /// Snapshot do estado para a interface.
    pub fn status(&self) -> MixerStatus {
        let now = Instant::now();
        let st = self.shared.state.lock();
        MixerStatus {
            preview: st.preview,
            program: st.program,
            transition: st.transition.map(|tr| TransitionStatus {
                kind: tr.kind,
                progress: tr.progress(now),
                manual: tr.is_manual(),
            }),
            ftb_active: st.ftb_target || st.ftb_level > 0.0,
            ftb_level: st.ftb_level,
            master_levels: self.shared.master_meter.levels(),
            master_volume: st.master_volume,
            master_muted: st.master_muted,
            loudness: *self.shared.loudness_status.lock(),
            stats: *self.shared.stats.lock(),
            overlays: st.overlays.each_ref().map(OverlayChannel::status),
        }
    }

    /// Para a thread de renderização (também chamado no `Drop`).
    pub fn stop(&mut self) {
        self.shared.running.store(false, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
            tracing::info!("mixer parado");
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------
// Thread de renderização
// ---------------------------------------------------------------------------

/// Tudo que um quadro precisa, copiado do estado sob o lock.
struct FramePlan {
    preview: Option<SourceHandle>,
    program: Option<SourceHandle>,
    transition: Option<(
        TransitionKind,
        Option<SourceHandle>,
        Option<SourceHandle>,
        f32,
    )>,
    /// Peso de cada fonte no áudio "segue o vídeo".
    audio_weights: Vec<(InputId, SourceHandle, f32)>,
    /// Quem usa o áudio de quem (câmera → microfone).
    audio_links: Vec<(InputId, InputId)>,
    /// Camadas de overlay no Output (de baixo para cima): camada, quadro, efeito e ponto dele.
    overlays: Vec<(usize, Arc<FrameSlot>, TransitionKind, f32)>,
    /// Camadas só no Preview.
    preview_overlays: Vec<Arc<FrameSlot>>,
    ftb_level: f32,
    master_volume: f32,
    master_muted: bool,
    loudness: LoudnessConfig,
    loudness_reset: bool,
    sinks: Vec<(Arc<dyn ProgramSink>, u8)>,
    /// Saídas por entrada: a entrada (se ainda existe) e a saída.
    input_sinks: Vec<(InputId, Option<SourceHandle>, Arc<dyn ProgramSink>)>,
}

fn plan_frame(shared: &Shared, now: Instant, frame_duration: Duration) -> FramePlan {
    let mut st = shared.state.lock();

    // Avança/conclui transição automática.
    if let Some(tr) = st.transition
        && !tr.is_manual()
        && tr.progress(now) >= 1.0
    {
        shared.complete_transition(&mut st, tr);
    }

    // Avança o Fade To Black.
    let step = if st.ftb_duration.is_zero() {
        1.0
    } else {
        frame_duration.as_secs_f32() / st.ftb_duration.as_secs_f32()
    };
    st.ftb_level = if st.ftb_target {
        (st.ftb_level + step).min(1.0)
    } else {
        (st.ftb_level - step).max(0.0)
    };

    // Efeitos das camadas de overlay (entrada removida → camada vazia).
    let st = &mut *st;
    for (channel, ch) in st.overlays.iter_mut().enumerate() {
        if ch.input.is_some_and(|id| !st.sources.contains_key(&id)) {
            ch.input = None;
            ch.on = false;
            ch.level = 0.0;
        }
        if ch.preview.is_some_and(|id| !st.sources.contains_key(&id)) {
            ch.preview = None;
        }
        let before = ch.input;
        ch.step(frame_duration);
        if let (Some(input), None) = (before, ch.input) {
            shared.emit(MixerEvent::OverlayEnded { channel, input });
        }
    }
    let overlays = st
        .overlays
        .iter()
        .enumerate()
        .filter(|(_, ch)| ch.level > 0.0)
        .filter_map(|(i, ch)| {
            let slot = Arc::clone(&st.sources.get(&ch.input?)?.video);
            Some((i, slot, ch.effect.kind, ch.level))
        })
        .collect();
    let preview_overlays = st
        .overlays
        .iter()
        .filter_map(|ch| Some(Arc::clone(&st.sources.get(&ch.preview?)?.video)))
        .collect();
    let overlay_level = |id: &InputId| {
        st.overlays
            .iter()
            .filter(|ch| ch.input == Some(*id))
            .map(|ch| ch.level)
            .fold(0.0f32, f32::max)
    };

    let get = |id: Option<InputId>| id.and_then(|id| st.sources.get(&id).cloned());
    let transition = st
        .transition
        .map(|tr| (tr.kind, get(tr.from), get(tr.to), tr.progress(now)));

    let audio_weights = st
        .sources
        .iter()
        .map(|(id, src)| {
            let on_air = match st.transition {
                Some(tr) => {
                    let p = tr.progress(now);
                    let mut w = 0.0;
                    if tr.from == Some(*id) {
                        w += 1.0 - p;
                    }
                    if tr.to == Some(*id) {
                        w += p;
                    }
                    w.min(1.0)
                }
                None => {
                    if st.program == Some(*id) {
                        1.0
                    } else {
                        0.0
                    }
                }
            };
            // Entrada numa camada de overlay também está no ar (áudio segue o vídeo).
            (*id, src.clone(), on_air.max(overlay_level(id)))
        })
        .collect::<Vec<_>>();
    // Áudio compartilhado: no ar o tanto que as entradas que o usam estão. Na
    // troca entre duas câmeras com o mesmo microfone, uma sai enquanto a outra
    // entra e a soma fica em 1: o som não cai.
    let base: HashMap<InputId, f32> = audio_weights.iter().map(|(id, _, w)| (*id, *w)).collect();
    let audio_weights = audio_weights
        .into_iter()
        .map(|(id, src, own)| {
            let users: f32 = st
                .audio_links
                .iter()
                .filter(|(_, from)| **from == id)
                .filter_map(|(user, _)| base.get(user))
                .sum();
            // Título no ar com esta entrada numa camada Entrada: o som vai junto.
            let carriers: f32 = st
                .audio_carry
                .iter()
                .filter(|(_, carried)| carried.contains(&id))
                .filter_map(|(carrier, _)| base.get(carrier))
                .sum();
            (id, src, (own + users + carriers).min(1.0))
        })
        .collect();
    let audio_links = st
        .audio_links
        .iter()
        .filter(|(user, from)| st.sources.contains_key(user) && st.sources.contains_key(from))
        .map(|(user, from)| (*user, *from))
        .collect();

    FramePlan {
        preview: get(st.preview),
        program: get(st.program),
        transition,
        audio_weights,
        audio_links,
        overlays,
        preview_overlays,
        ftb_level: st.ftb_level,
        master_volume: st.master_volume,
        master_muted: st.master_muted,
        loudness: st.loudness,
        loudness_reset: std::mem::take(&mut st.loudness_reset),
        sinks: st
            .sinks
            .iter()
            .map(|(_, s, m)| (Arc::clone(s), *m))
            .collect(),
        input_sinks: st
            .input_sinks
            .iter()
            .map(|(_, id, s)| (*id, st.sources.get(id).cloned(), Arc::clone(s)))
            .collect(),
    }
}

/// O quadro de `src` para desenhar (a placa converte o YUV de origem sozinha:
/// não anota que alguém quer RGBA).
fn latest_or_black(src: Option<&SourceHandle>, black: &Arc<VideoFrame>) -> Arc<VideoFrame> {
    src.and_then(|s| s.video.peek())
        .filter(|f| f.same_size(black))
        .unwrap_or_else(|| Arc::clone(black))
}

/// O quadro de `src` em RGBA (MultiCorder, saída de uma entrada crua): a
/// entrada volta a converter no processador enquanto alguém pede assim.
fn rgba_or_black(src: Option<&SourceHandle>, black: &Arc<VideoFrame>) -> Arc<VideoFrame> {
    src.and_then(|s| s.video.latest())
        .filter(|f| f.same_size(black))
        .unwrap_or_else(|| Arc::clone(black))
}

/// Avisa todas as entradas onde o mixer está desenhando. Saindo da placa, a
/// que mandou o último quadro cru com ajustes é ajustada de novo (numa thread
/// dela, não nesta).
fn tell_sources(shared: &Shared, on_gpu: bool) {
    for source in shared.state.lock().sources.values() {
        source.on_gpu.store(on_gpu, Ordering::Release);
        if !on_gpu {
            source.look.mixer_left_gpu(&source.video);
        }
    }
}

/// Estado de áudio mantido entre quadros (rampas anti-estalo).
struct AudioMixState {
    /// Áudio cru deste quadro das entradas com saída própria (MultiCorder).
    raw: HashMap<InputId, Vec<f32>>,
    last_gain: HashMap<InputId, f32>,
    scratch: Vec<f32>,
    loudness: LoudnessProcessor,
    master_gain: f32,
}

impl AudioMixState {
    fn mix(&mut self, plan: &FramePlan, frames: usize) -> Vec<f32> {
        let channels = AUDIO_FORMAT.channels;
        let mut master = vec![0.0f32; frames * channels];
        self.scratch.resize(frames * channels, 0.0);

        let linked_to = |id: &InputId| {
            plan.audio_links
                .iter()
                .find(|(user, _)| user == id)
                .map(|(_, from)| *from)
        };
        // Áudio cru guardado para o MultiCorder: da própria entrada gravada ou
        // do áudio que ela usa (a câmera grava com o microfone dela).
        let wants_raw = |id: &InputId| {
            plan.input_sinks
                .iter()
                .any(|(i, _, _)| i == id || linked_to(i) == Some(*id))
        };
        let mut seen = Vec::with_capacity(plan.audio_weights.len());
        for (id, src, on_air) in &plan.audio_weights {
            src.audio.lock().pull(&mut self.scratch);
            // Entrada que usa o áudio de outra: o próprio (se tiver) é descartado;
            // o som dela sai pelo canal do áudio que usa, uma vez só.
            if linked_to(id).is_some() {
                continue;
            }
            seen.push(*id);
            // Canais (esquerdo nos dois, mono…) e ganho de entrada: corrigem a
            // fonte, então valem também na gravação crua.
            src.controls.prepare(&mut self.scratch);
            // Cópia crua (antes do volume) para quem grava esta entrada sozinha.
            if wants_raw(id) {
                let raw = self.raw.entry(*id).or_default();
                raw.clear();
                raw.extend_from_slice(&self.scratch);
            }

            let controls = &src.controls;
            let volume = controls.volume.get();
            for s in &mut self.scratch {
                *s *= volume;
            }
            controls.meter.update(peak_levels(&self.scratch));

            // Áudio usado por outras entradas segue sempre o vídeo delas.
            let shared = plan.audio_links.iter().any(|(_, from)| from == id);
            let target = if controls.is_muted() {
                0.0
            } else if controls.follows_video() || shared {
                *on_air
            } else {
                1.0
            };
            let start = self.last_gain.get(id).copied().unwrap_or(target);
            self.last_gain.insert(*id, target);
            if start == 0.0 && target == 0.0 {
                continue;
            }
            // Rampa linear de ganho ao longo do bloco: evita estalos em cortes.
            let step = (target - start) / frames.max(1) as f32;
            for (i, (dst, src)) in master
                .chunks_exact_mut(channels)
                .zip(self.scratch.chunks_exact(channels))
                .enumerate()
            {
                let g = start + step * i as f32;
                for (d, s) in dst.iter_mut().zip(src) {
                    *d += s * g;
                }
            }
        }
        self.last_gain.retain(|id, _| seen.contains(id));
        // MultiCorder de uma câmera com áudio de outra entrada: grava esse áudio.
        for (user, from) in &plan.audio_links {
            if plan.input_sinks.iter().any(|(i, _, _)| i == user)
                && let Some(raw) = self.raw.get(from).cloned()
            {
                self.raw.insert(*user, raw);
            }
        }

        // Loudness: normalização sobre o programa, antes do fader do master.
        self.loudness.set_config(plan.loudness);
        if plan.loudness_reset {
            self.loudness.reset();
        }
        self.loudness
            .normalize(&mut master, loudness::block_seconds(frames));

        // Fader, mute e FTB do master (com rampa anti-estalo).
        let target = if plan.master_muted {
            0.0
        } else {
            plan.master_volume * (1.0 - plan.ftb_level)
        };
        let start = self.master_gain;
        let step = (target - start) / frames.max(1) as f32;
        for (i, frame) in master.chunks_exact_mut(channels).enumerate() {
            let g = start + step * i as f32;
            for s in frame {
                *s *= g;
            }
        }
        self.master_gain = target;

        // Limitador de pico real (se ligado) e medição do que sai.
        self.loudness.limit_and_measure(&mut master);
        for s in &mut master {
            *s = s.clamp(-1.0, 1.0);
        }
        master
    }
}

/// Quadros esperando o vídeo do compositor (a placa entrega depois). Passou
/// disso, a placa não está dando conta: os mais velhos saem sem vídeo.
const MAX_PENDING: usize = 8;

/// Por quanto tempo um pedido de Preview/Program em RGBA vale (a tela no
/// OpenGL pede a cada pintura; a foto e as miniaturas, de vez em quando).
const WANTED: Duration = Duration::from_secs(1);

/// Quando alguém pediu um quadro pela última vez (ms desde `start` + 1).
struct Wanted {
    start: Instant,
    at: AtomicU64,
}

impl Wanted {
    fn new() -> Self {
        let wanted = Self {
            start: Instant::now(),
            at: AtomicU64::new(0),
        };
        // Começa pedido: quem olha logo de cara já recebe o quadro de verdade.
        wanted.touch();
        wanted
    }

    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX - 1) + 1
    }

    fn touch(&self) {
        self.at.store(self.now(), Ordering::Release);
    }

    fn recent(&self) -> bool {
        let at = self.at.load(Ordering::Acquire);
        at > 0 && self.now().saturating_sub(at) <= WANTED.as_millis() as u64
    }
}

/// Uma saída num quadro: a combinação de camadas dela, o formato YUV que
/// prefere e, se é a vertical desenhada pela placa, qual do pedido.
struct Delivery {
    sink: Arc<dyn ProgramSink>,
    key: u8,
    yuv: Option<YuvFormat>,
    vertical: Option<usize>,
}

/// Um quadro já misturado (áudio) esperando o vídeo dele.
struct Pending {
    index: u64,
    /// As saídas do quadro.
    sinks: Vec<Delivery>,
    /// Áudio do quadro (só se há saídas).
    audio: Option<Arc<[f32]>>,
    /// O Program foi pedido em RGBA (o entregue é de verdade).
    rgba_program: bool,
}

/// O pedido de desenho do quadro `index`: só junta os quadros mais recentes.
fn frame_job(plan: &FramePlan, index: u64, black: &Arc<VideoFrame>) -> FrameJob {
    let base = match &plan.transition {
        Some((kind, from, to, p)) => BaseJob::Transition {
            kind: *kind,
            from: latest_or_black(from.as_ref(), black),
            to: latest_or_black(to.as_ref(), black),
            t: *p,
        },
        None => BaseJob::Single(latest_or_black(plan.program.as_ref(), black)),
    };
    FrameJob {
        index,
        preview: latest_or_black(plan.preview.as_ref(), black),
        preview_layers: plan
            .preview_overlays
            .iter()
            .filter_map(|slot| slot.peek())
            .collect(),
        base,
        layers: plan
            .overlays
            .iter()
            .filter_map(|(ch, slot, kind, level)| {
                Some(LayerJob {
                    channel: *ch,
                    frame: slot.peek()?,
                    kind: *kind,
                    level: *level,
                })
            })
            .collect(),
        ftb: plan.ftb_level,
        variants: Vec::new(),
        yuv: Vec::new(),
        verticals: Vec::new(),
        rgba_preview: true,
        rgba_program: true,
    }
}

/// Publica Preview e Program para a interface, só quando mudaram.
fn publish(
    shared: &Shared,
    out: &FrameOutput,
    last_preview: &mut Option<Arc<VideoFrame>>,
    last_program: &mut Option<Arc<VideoFrame>>,
) {
    if !last_preview
        .as_ref()
        .is_some_and(|l| Arc::ptr_eq(l, &out.preview))
    {
        shared.preview_out.publish(Arc::clone(&out.preview));
        *last_preview = Some(Arc::clone(&out.preview));
    }
    if !last_program
        .as_ref()
        .is_some_and(|l| Arc::ptr_eq(l, &out.program))
    {
        shared.program_out.publish(Arc::clone(&out.program));
        *last_program = Some(Arc::clone(&out.program));
    }
}

fn render_loop(shared: &Shared) {
    let format = shared.format;
    let frame_duration = format.frame_duration();
    let black = Arc::new(VideoFrame::black(format.width, format.height));
    let mut audio = AudioMixState {
        raw: HashMap::new(),
        last_gain: HashMap::new(),
        scratch: Vec::new(),
        loudness: LoudnessProcessor::default(),
        master_gain: 1.0,
    };
    let mut last_preview: Option<Arc<VideoFrame>> = None;
    let mut last_program: Option<Arc<VideoFrame>> = None;
    let mut compositor: Box<dyn Compositor> = Box::new(CpuCompositor);
    let mut pending: VecDeque<Pending> = VecDeque::new();

    let start = Instant::now();
    let mut index: u64 = 0;
    let mut dropped: u64 = 0;
    let mut window_start = Instant::now();
    let mut window_frames = 0u32;
    let mut window_render = Duration::ZERO;

    while shared.running.load(Ordering::Acquire) {
        // Relógio ideal: o quadro N deve sair em start + N * duração.
        let target = start + format.pts_of(index);
        let now = Instant::now();
        if now < target {
            thread::sleep(target - now);
        } else if now.duration_since(target) > frame_duration * 4 {
            // Muito atrasado (sistema sobrecarregado): pula quadros.
            let elapsed = now.duration_since(start).as_nanos();
            let should_be = (elapsed * u128::from(format.fps_num)
                / (1_000_000_000u128 * u128::from(format.fps_den)))
                as u64;
            if should_be > index {
                dropped += should_be - index;
                index = should_be;
            }
        }

        let t0 = Instant::now();
        let plan = plan_frame(shared, t0, frame_duration);

        // ---- quem desenha este quadro (troca antes de montar o pedido: a
        // vertical só vai para a placa se é ela quem desenha)
        if let Some(next) = shared.compositor_next.lock().take() {
            compositor = next;
            *shared.compositor_info.lock() = CompositorInfo {
                label: compositor.label(),
                on_gpu: compositor.on_gpu(),
                failure: None,
            };
            tracing::info!("mixer desenhando em: {}", compositor.label());
            tell_sources(shared, compositor.on_gpu());
        }
        let on_gpu = compositor.on_gpu();

        // ---- vídeo: o pedido do quadro (quem desenha é o compositor)
        let mut job = frame_job(&plan, index, &black);
        // Camadas com algo no ar neste quadro.
        let active: u8 = job.layers.iter().fold(0, |m, l| m | (1 << l.channel));
        // Cada saída recebe o Program com as camadas dela (gravação limpa): só
        // monta outra versão se alguém pede e há uma camada que ele não quer.
        let mut sinks: Vec<Delivery> = Vec::with_capacity(plan.sinks.len());
        for (sink, mask) in &plan.sinks {
            let key = if mask & active == active {
                ALL_OVERLAYS
            } else {
                *mask & active
            };
            // A vertical 9:16 da engine: com o mixer na placa, a placa desenha
            // e a saída não precisa do Program em RGBA nem em YUV.
            let vertical = on_gpu.then(|| sink.vertical()).flatten().map(|v| {
                job.verticals.push((key, v));
                job.verticals.len() - 1
            });
            sinks.push(Delivery {
                sink: Arc::clone(sink),
                key,
                yuv: sink.wants_yuv(),
                vertical,
            });
        }
        for d in sinks.iter().filter(|d| d.vertical.is_none()) {
            if d.key != ALL_OVERLAYS && !job.variants.contains(&d.key) {
                job.variants.push(d.key);
            }
            // Com o mixer na placa, a placa já entrega no formato da saída
            // (NV12 nos encoders, UYVY/v210 no NDI e no SDI).
            if let Some(format) = d.yuv
                && !job.yuv.contains(&(d.key, format))
            {
                job.yuv.push((d.key, format));
            }
        }

        // Preview e Program em RGBA só para quem usa: uma saída sem YUV (a
        // gravação no processador, a vertical no processador) ou alguém lendo
        // há pouco (a tela no OpenGL, a foto). Com a janela mostrando da placa,
        // o resto fica lá.
        job.rgba_preview = shared.preview_wanted.recent();
        job.rgba_program = shared.program_wanted.recent()
            || sinks.iter().any(|d| {
                d.vertical.is_none()
                    && d.key == ALL_OVERLAYS
                    && d.yuv.is_none()
                    && d.sink.wants_video()
            });

        // ---- áudio
        let frames = AUDIO_FORMAT.samples_for_frame(&format, index);
        audio.raw.retain(|id, _| {
            plan.input_sinks.iter().any(|(i, _, _)| i == id)
                || plan.audio_links.iter().any(|(_, from)| from == id)
        });
        for raw in audio.raw.values_mut() {
            raw.clear();
        }
        let master = audio.mix(&plan, frames);
        shared.master_meter.update(peak_levels(&master));
        *shared.loudness_status.lock() = audio.loudness.status();

        // O áudio deste quadro espera o vídeo dele (a placa entrega depois).
        pending.push_back(Pending {
            index,
            audio: (!sinks.is_empty()).then(|| Arc::from(master)),
            sinks,
            rgba_program: job.rgba_program,
        });
        while pending.len() > MAX_PENDING {
            pending.pop_front();
            dropped += 1;
        }

        // ---- desenho
        let outputs = if compositor.on_gpu() {
            match compositor.render(job.clone()) {
                Ok(outputs) => outputs,
                Err(e) => {
                    // A placa falhou: volta para o processador sem parar o ar.
                    tracing::warn!(
                        "placa de vídeo saiu do mixer: {e}; voltando para o processador"
                    );
                    compositor = Box::new(CpuCompositor);
                    *shared.compositor_info.lock() = CompositorInfo {
                        label: compositor.label(),
                        on_gpu: false,
                        failure: Some(e),
                    };
                    tell_sources(shared, false);
                    vec![render_cpu(&job.for_cpu())]
                }
            }
        } else {
            vec![render_cpu(&job)]
        };

        // ---- publicação (UI só recebe quando o quadro muda de fato) e saídas
        for out in outputs {
            // Quadros que a placa não entregou: saem sem vídeo nem áudio.
            while pending.front().is_some_and(|p| p.index < out.index) {
                pending.pop_front();
                dropped += 1;
            }
            let Some(done) = pending.pop_front_if(|p| p.index == out.index) else {
                continue;
            };
            publish(shared, &out, &mut last_preview, &mut last_program);
            if done.rgba_program {
                shared.program_fresh.fetch_add(1, Ordering::AcqRel);
            }
            if let Some(audio_tick) = done.audio {
                for d in &done.sinks {
                    d.sink.push(&ProgramTick {
                        index: done.index,
                        pts: format.pts_of(done.index),
                        duration: format.pts_of(done.index + 1) - format.pts_of(done.index),
                        video: Arc::clone(out.variant(d.key)),
                        yuv: d.yuv.and_then(|f| out.yuv(d.key, f).cloned()),
                        vertical: d
                            .vertical
                            .and_then(|i| out.verticals.get(i).cloned().flatten()),
                        audio: Arc::clone(&audio_tick),
                    });
                }
            }
        }
        // MultiCorder: cada entrada crua, no mesmo relógio do Program.
        for (id, src, sink) in &plan.input_sinks {
            let video = rgba_or_black(src.as_ref(), &black);
            let samples = frames * AUDIO_FORMAT.channels;
            let audio_raw: Arc<[f32]> = match audio.raw.get(id) {
                Some(raw) if raw.len() == samples => Arc::from(raw.as_slice()),
                _ => Arc::from(vec![0.0f32; samples]),
            };
            sink.push(&ProgramTick {
                index,
                pts: format.pts_of(index),
                duration: format.pts_of(index + 1) - format.pts_of(index),
                video,
                yuv: None,
                vertical: None,
                audio: audio_raw,
            });
        }

        // ---- estatísticas (janela de 1 s)
        window_render += t0.elapsed();
        window_frames += 1;
        index += 1;
        let window = window_start.elapsed();
        if window >= Duration::from_secs(1) {
            let mut stats = shared.stats.lock();
            stats.fps = window_frames as f32 / window.as_secs_f32();
            stats.render_time_ms = window_render.as_secs_f32() * 1000.0 / window_frames as f32;
            stats.dropped_frames = dropped;
            stats.frame_count = index;
            window_start = Instant::now();
            window_frames = 0;
            window_render = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertical::VerticalFrame;
    use sintonia_core::{YuvFrame, YuvLayout, YuvMatrix};

    const FMT: VideoFormat = VideoFormat::new(32, 18, 100, 1);
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    fn source(color: [u8; 4]) -> SourceHandle {
        let h = SourceHandle::new();
        h.video
            .publish(Arc::new(VideoFrame::solid(FMT.width, FMT.height, color)));
        h
    }

    fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Fonte "ao vivo" (câmera, microfone): áudio constante `value` chegando
    /// sem parar, até `feeding` virar falso. Empurra pelo relógio, não pelas
    /// voltas — no Mac do CI um sleep curto às vezes dura bem mais, e a fonte
    /// atrasaria sozinha — e fica 100 ms à frente (a fila guarda 0,5 s).
    fn feed_live_audio(
        src: &SourceHandle,
        value: f32,
        feeding: &Arc<AtomicBool>,
    ) -> thread::JoinHandle<()> {
        let audio = src.audio.clone();
        let feeding = Arc::clone(feeding);
        let rate = f64::from(AUDIO_FORMAT.sample_rate);
        thread::spawn(move || {
            let start = Instant::now();
            let mut pushed = 0usize; // amostras por canal
            while feeding.load(Ordering::Relaxed) {
                let due = (start.elapsed().as_secs_f64() * rate) as usize + 4_800;
                if due > pushed {
                    audio.lock().push(&vec![value; (due - pushed) * 2]);
                    pushed = due;
                }
                thread::sleep(Duration::from_millis(5));
            }
        })
    }

    fn program_pixel(m: &Mixer) -> Option<[u8; 4]> {
        m.program_frame().and_then(|(_, f)| f.pixel(0, 0))
    }

    #[test]
    fn cut_swaps_preview_and_program() {
        let m = Mixer::start(FMT).expect("mixer");
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(a, source(RED));
        m.add_source(b, source(BLUE));

        m.set_preview(Some(a));
        m.cut();
        assert_eq!(m.program(), Some(a));
        assert_eq!(m.preview(), None);
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));

        m.set_preview(Some(b));
        m.cut();
        assert_eq!(m.program(), Some(b));
        assert_eq!(m.preview(), Some(a));
        assert!(wait_until(|| program_pixel(&m) == Some(BLUE)));
    }

    #[test]
    fn auto_transition_completes_and_emits_events() {
        let m = Mixer::start(FMT).expect("mixer");
        let events = m.events();
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(a, source(RED));
        m.add_source(b, source(BLUE));
        m.set_preview(Some(a));
        m.cut();
        m.set_preview(Some(b));
        m.transition(TransitionConfig::new(TransitionKind::Fade, 100));
        assert!(m.status().transition.is_some());
        assert!(wait_until(|| m.program() == Some(b)));
        assert_eq!(m.preview(), Some(a));
        assert!(wait_until(|| program_pixel(&m) == Some(BLUE)));

        let evs: Vec<_> = events.try_iter().collect();
        assert!(evs.contains(&MixerEvent::TransitionStarted {
            from: Some(a),
            to: Some(b)
        }));
        assert!(evs.contains(&MixerEvent::ProgramChanged {
            previous: Some(a),
            current: Some(b)
        }));
    }

    #[test]
    fn tbar_drives_transition_manually() {
        let m = Mixer::start(FMT).expect("mixer");
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(a, source(RED));
        m.add_source(b, source(BLUE));
        m.set_preview(Some(a));
        m.cut();
        m.set_preview(Some(b));

        m.set_tbar(0.5, TransitionKind::Fade);
        let st = m.status();
        let tr = st.transition.expect("transição manual");
        assert!(tr.manual);
        assert!((tr.progress - 0.5).abs() < f32::EPSILON);
        assert_eq!(m.program(), Some(a));

        // Voltar a zero cancela.
        m.set_tbar(0.0, TransitionKind::Fade);
        assert!(m.status().transition.is_none());
        assert_eq!(m.program(), Some(a));

        // Ir até o fim conclui.
        m.set_tbar(0.3, TransitionKind::Fade);
        m.set_tbar(1.0, TransitionKind::Fade);
        assert_eq!(m.program(), Some(b));
        assert_eq!(m.preview(), Some(a));
    }

    #[test]
    fn fade_to_black_darkens_program() {
        let m = Mixer::start(FMT).expect("mixer");
        let a = InputId::from_raw(1);
        m.add_source(a, source(RED));
        m.set_preview(Some(a));
        m.cut();
        m.toggle_fade_to_black(Duration::from_millis(50));
        assert!(wait_until(|| program_pixel(&m) == Some([0, 0, 0, 255])));
        m.toggle_fade_to_black(Duration::from_millis(50));
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));
    }

    struct CollectSink(Mutex<Vec<ProgramTick>>);

    impl ProgramSink for CollectSink {
        fn push(&self, tick: &ProgramTick) {
            self.0.lock().push(tick.clone());
        }
    }

    /// Saída que pede YUV (NV12 como os encoders, UYVY como o NDI).
    struct YuvSink(YuvFormat, Mutex<Vec<ProgramTick>>);

    impl ProgramSink for YuvSink {
        fn push(&self, tick: &ProgramTick) {
            self.1.lock().push(tick.clone());
        }

        fn wants_yuv(&self) -> Option<YuvFormat> {
            Some(self.0)
        }
    }

    #[test]
    fn sinks_receive_video_and_audio_follow_video() {
        let m = Mixer::start(FMT).expect("mixer");
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        let src_a = source(RED);
        let src_b = source(BLUE);
        // Muito áudio em ambas as fontes; só `a` estará no Program.
        src_a.audio.lock().push(&vec![0.5; 48_000]);
        src_b.audio.lock().push(&vec![0.25; 48_000]);
        m.add_source(a, src_a);
        m.add_source(b, src_b);
        m.set_preview(Some(a));
        m.cut();

        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);

        let ticks = sink.0.lock();
        // Em ordem e sem repetir. Saltos podem acontecer: atrasado mais de 4
        // quadros (sistema sobrecarregado, como o Mac do CI), o mixer pula
        // quadros de propósito — e o pts acompanha o índice, sem deriva.
        for w in ticks.windows(2) {
            assert!(w[1].index > w[0].index, "índices em ordem");
            assert!(w[1].pts > w[0].pts);
        }
        let last = ticks.last().expect("ticks");
        assert_eq!(last.audio.len(), 480 * 2); // 48 kHz / 100 fps, estéreo
        assert_eq!(last.video.pixel(0, 0), Some(RED));
        // Somente a fonte `a` (0.5) deve estar no master.
        assert!(last.audio.iter().all(|s| (*s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn left_only_microphone_goes_to_both_sides_with_gain() {
        use sintonia_core::audio::ChannelMode;
        let m = Mixer::start(FMT).expect("mixer");
        let mic = InputId::from_raw(1);
        let mic_src = source(BLUE);
        mic_src.controls.set_follow_video(false);
        mic_src
            .controls
            .set_channel_mode(ChannelMode::EsquerdoNosDois);
        mic_src.controls.set_gain_db(6.0206); // ×2
        // Só o lado esquerdo tem som (placa com o microfone na entrada 1).
        let left_only: Vec<f32> = (0..48_000)
            .map(|i| if i % 2 == 0 { 0.2 } else { 0.0 })
            .collect();
        mic_src.audio.lock().push(&left_only);
        m.add_source(mic, mic_src);

        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);
        let ticks = sink.0.lock();
        let last = ticks.last().expect("ticks");
        assert!(
            last.audio.iter().all(|s| (*s - 0.4).abs() < 1e-3),
            "{:?}",
            &last.audio[..4]
        );
    }

    #[test]
    fn camera_uses_audio_routed_from_microphone() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam, mic) = (InputId::from_raw(1), InputId::from_raw(2));
        // Microfone sempre ligado por conta própria...
        let mic_src = source(BLUE);
        mic_src.controls.set_follow_video(false);
        mic_src.audio.lock().push(&vec![0.25; 48_000]);
        // ...e a câmera tem um áudio próprio que não deve sair.
        let cam_src = source(RED);
        cam_src.audio.lock().push(&vec![0.5; 48_000]);
        m.add_source(mic, mic_src);
        m.add_source(cam, cam_src);
        m.set_audio_link(cam, Some(mic));
        m.set_preview(Some(cam));
        m.cut();

        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);
        let ticks = sink.0.lock();
        let last = ticks.last().expect("ticks");
        // Só o microfone, uma vez (0.25): nem em dobro nem o áudio da câmera.
        assert!(
            last.audio.iter().all(|s| (*s - 0.25).abs() < 1e-6),
            "{:?}",
            &last.audio[..4]
        );
    }

    #[test]
    fn title_carries_audio_of_its_input_layers_while_on_air() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam, title, other) = (
            InputId::from_raw(1),
            InputId::from_raw(2),
            InputId::from_raw(3),
        );
        // Câmera com som (áudio automático: só toca no ar), sem parar.
        let cam_src = source(RED);
        let feeding = Arc::new(AtomicBool::new(true));
        let feeder = feed_live_audio(&cam_src, 0.25, &feeding);
        m.add_source(cam, cam_src);
        m.add_source(title, source(BLUE));
        m.add_source(other, source(BLUE));
        m.set_audio_carry(title, vec![cam]);
        m.set_preview(Some(title));
        m.cut();
        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        // Título no ar (a câmera não): o som da câmera sai, uma vez só.
        assert!(wait_until(|| sink.0.lock().last().is_some_and(|t| (t
            .audio[0]
            - 0.25)
            .abs()
            < 1e-4)));
        // Desligado: título no ar sem som.
        m.set_audio_carry(title, Vec::new());
        sink.0.lock().clear();
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        assert!(
            sink.0
                .lock()
                .last()
                .is_some_and(|t| t.audio.iter().all(|s| s.abs() < 1e-6)),
            "sem o som das camadas o título não tem som"
        );
        // Ligado de novo e corte para outra entrada: o som sai do ar.
        m.set_audio_carry(title, vec![cam]);
        m.set_preview(Some(other));
        m.cut();
        sink.0.lock().clear();
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);
        m.remove_source(cam);
        feeding.store(false, Ordering::Relaxed);
        let _ = feeder.join();
        let ticks = sink.0.lock();
        assert!(
            ticks
                .last()
                .is_some_and(|t| t.audio.iter().all(|s| s.abs() < 1e-6)),
            "título fora do ar: sem o som da câmera"
        );
        assert!(m.shared.state.lock().audio_carry[&title].is_empty());
    }

    #[test]
    fn cameras_sharing_one_microphone_keep_audio_on_when_switching() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam1, cam2, mic, other) = (
            InputId::from_raw(1),
            InputId::from_raw(2),
            InputId::from_raw(3),
            InputId::from_raw(4),
        );
        let mic_src = source(BLUE);
        // Microfone "ao vivo": áudio chegando sem parar.
        let feeding = Arc::new(AtomicBool::new(true));
        let feeder = feed_live_audio(&mic_src, 0.25, &feeding);
        m.add_source(mic, mic_src);
        m.add_source(cam1, source(RED));
        m.add_source(cam2, source(RED));
        m.add_source(other, source(BLUE));
        m.set_audio_link(cam1, Some(mic));
        m.set_audio_link(cam2, Some(mic));
        m.set_preview(Some(cam1));
        m.cut();

        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        // Espera o microfone soar (a fila enche antes de tocar).
        assert!(wait_until(|| sink.0.lock().last().is_some_and(|t| (t
            .audio[0]
            - 0.25)
            .abs()
            < 1e-4)));
        // Fade câmera 1 → câmera 2: o som do microfone não pode cair no meio.
        m.set_preview(Some(cam2));
        sink.0.lock().clear();
        m.transition(TransitionConfig::new(TransitionKind::Fade, 200));
        assert!(wait_until(|| sink.0.lock().len() >= 40));
        {
            let ticks = sink.0.lock();
            for t in ticks.iter() {
                assert!(
                    t.audio.iter().all(|s| (*s - 0.25).abs() < 1e-4),
                    "o áudio caiu no quadro {}: {:?}",
                    t.index,
                    &t.audio[..2]
                );
            }
        }
        // Corte para uma entrada sem esse microfone: aí o som sai.
        m.set_preview(Some(other));
        m.cut();
        sink.0.lock().clear();
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);
        feeding.store(false, Ordering::Relaxed);
        let _ = feeder.join();
        let ticks = sink.0.lock();
        let last = ticks.last().expect("ticks");
        assert!(
            last.audio.iter().all(|s| s.abs() < 1e-6),
            "{:?}",
            &last.audio[..2]
        );
    }

    #[test]
    fn overlay_events_tell_when_an_input_enters_and_leaves_a_channel() {
        let m = Mixer::start(FMT).expect("mixer");
        let events = m.events();
        let (a, b) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(a, source(RED));
        m.add_source(b, source(BLUE));
        m.set_overlay_effect(0, TransitionConfig::new(TransitionKind::Cut, 0));
        m.set_overlay_effect(1, TransitionConfig::new(TransitionKind::Fade, 60));
        let next = || {
            events
                .recv_timeout(Duration::from_secs(2))
                .expect("evento do mixer")
        };
        // Cut: entra e sai na hora.
        m.overlay_in(0, a);
        assert!(matches!(next(), MixerEvent::OverlayStarted { channel: 0, input } if input == a));
        m.overlay_out(0);
        assert!(matches!(next(), MixerEvent::OverlayEnded { channel: 0, input } if input == a));
        // Trocar a entrada da camada: a anterior sai.
        m.overlay_in(1, a);
        assert!(matches!(next(), MixerEvent::OverlayStarted { channel: 1, input } if input == a));
        m.overlay_in(1, b);
        assert!(matches!(next(), MixerEvent::OverlayEnded { channel: 1, input } if input == a));
        assert!(matches!(next(), MixerEvent::OverlayStarted { channel: 1, input } if input == b));
        // Fade: avisa quando termina de sair.
        m.overlay_out(1);
        assert!(matches!(next(), MixerEvent::OverlayEnded { channel: 1, input } if input == b));
    }

    #[test]
    fn overlay_channels_go_over_program_and_leave_with_effect() {
        let m = Mixer::start(FMT).expect("mixer");
        let events = m.events();
        let (cam, logo) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(cam, source(RED));
        m.add_source(logo, source(BLUE));
        m.set_preview(Some(cam));
        m.cut();
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));

        // Botão 2 da entrada: cobre o Program; o Preview não muda.
        m.set_overlay_effect(1, TransitionConfig::new(TransitionKind::Cut, 0));
        m.overlay_toggle(1, logo);
        assert!(wait_until(|| program_pixel(&m) == Some(BLUE)));
        assert_eq!(m.overlays()[1].input, Some(logo));
        assert!(!m.overlays()[0].is_busy());
        assert!(events.try_iter().any(|e| e
            == MixerEvent::OverlayStarted {
                channel: 1,
                input: logo
            }));

        // De novo no mesmo botão, agora com fade: sai e esvazia a camada.
        m.set_overlay_effect(1, TransitionConfig::new(TransitionKind::Fade, 200));
        m.overlay_toggle(1, logo);
        assert!(m.overlays()[1].leaving);
        assert!(wait_until(|| !m.overlays()[1].is_busy()));
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));

        // Remover a entrada também esvazia a camada.
        m.set_overlay_effect(0, TransitionConfig::new(TransitionKind::Cut, 0));
        m.overlay_in(0, logo);
        assert!(wait_until(|| program_pixel(&m) == Some(BLUE)));
        m.remove_source(logo);
        assert!(!m.overlays()[0].is_busy());
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));
    }

    #[test]
    fn preview_overlay_goes_to_output_on_next_transition() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam, logo) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(cam, source(RED));
        m.add_source(logo, source(BLUE));
        m.set_preview(Some(cam));
        let preview_pixel = || m.preview_frame().and_then(|(_, f)| f.pixel(0, 0));
        // Clique direito no 3: só no Preview.
        m.overlay_preview_toggle(2, logo);
        assert!(wait_until(|| preview_pixel() == Some(BLUE)));
        assert_ne!(program_pixel(&m), Some(BLUE));
        assert_eq!(m.overlays()[2].preview, Some(logo));
        // Corte: vai para o Output junto.
        m.set_overlay_effect(2, TransitionConfig::new(TransitionKind::Cut, 0));
        m.cut();
        assert!(wait_until(|| program_pixel(&m) == Some(BLUE)));
        assert_eq!(m.overlays()[2].input, Some(logo));
        assert_eq!(m.overlays()[2].preview, None);
    }

    #[test]
    fn input_sink_gets_raw_frame_and_audio_of_that_input() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam, logo) = (InputId::from_raw(1), InputId::from_raw(2));
        let cam_src = source(RED);
        cam_src.controls.volume.set(0.0); // volume não afeta a gravação crua
        cam_src.audio.lock().push(&vec![0.5; 48_000]);
        m.add_source(cam, cam_src);
        m.add_source(logo, source(BLUE));
        // No Output: logo por cima; a câmera nem está no Program.
        m.set_overlay_effect(0, TransitionConfig::new(TransitionKind::Cut, 0));
        m.overlay_in(0, logo);
        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_input_sink(cam, sink.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 10));
        m.remove_sink(id);
        let ticks = sink.0.lock();
        let last = ticks.last().expect("ticks");
        assert_eq!(last.video.pixel(0, 0), Some(RED));
        assert!(
            last.audio.iter().all(|s| (*s - 0.5).abs() < 1e-6),
            "{:?}",
            &last.audio[..4]
        );
        let n = ticks.len();
        drop(ticks);
        // Removida: não recebe mais (no máximo o quadro que já estava sendo
        // montado; com a máquina carregada, montar um quadro demora mais).
        thread::sleep(Duration::from_millis(200));
        let after = sink.0.lock().len();
        assert!(after <= n + 1, "removida: não recebe mais ({n} → {after})");
    }

    #[test]
    fn clean_sink_skips_unwanted_overlay_layers() {
        let m = Mixer::start(FMT).expect("mixer");
        let (cam, live) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(cam, source(RED));
        m.add_source(live, source(BLUE));
        m.set_preview(Some(cam));
        m.cut();
        m.set_overlay_effect(1, TransitionConfig::new(TransitionKind::Cut, 0));
        m.overlay_in(1, live);
        // Gravação sem a camada 2; transmissão com todas.
        let clean = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let full = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let clean_id = m.add_sink_with_overlays(clean.clone(), ALL_OVERLAYS & !(1 << 1));
        m.add_sink(full.clone());
        assert!(wait_until(
            || clean.0.lock().len() >= 5 && full.0.lock().len() >= 5
        ));
        let last = |s: &CollectSink| s.0.lock().last().and_then(|t| t.video.pixel(0, 0));
        assert_eq!(last(&clean), Some(RED));
        assert_eq!(last(&full), Some(BLUE));
        assert_eq!(program_pixel(&m), Some(BLUE), "o Output da tela tem todas");
        // Liga a camada 2 de novo na gravação.
        m.set_sink_overlays(clean_id, ALL_OVERLAYS);
        clean.0.lock().clear();
        assert!(wait_until(|| clean.0.lock().len() >= 3));
        assert_eq!(last(&clean), Some(BLUE));
    }

    #[test]
    fn removing_program_source_goes_black() {
        let m = Mixer::start(FMT).expect("mixer");
        let a = InputId::from_raw(1);
        m.add_source(a, source(RED));
        m.set_preview(Some(a));
        m.cut();
        assert!(wait_until(|| program_pixel(&m) == Some(RED)));
        m.remove_source(a);
        assert_eq!(m.program(), None);
        assert!(wait_until(|| program_pixel(&m) == Some([0, 0, 0, 255])));
    }

    /// Compositor de teste que entrega cada quadro um tique depois, como a
    /// placa. O quadro sai pintado com o próprio índice, para conferir que
    /// cada saída recebe o vídeo do quadro certo.
    struct LateCompositor {
        held: Option<FrameJob>,
        calls: u64,
        fail_after: u64,
    }

    impl Compositor for LateCompositor {
        fn label(&self) -> String {
            "Placa de teste".to_owned()
        }

        fn on_gpu(&self) -> bool {
            true
        }

        fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String> {
            self.calls += 1;
            if self.calls > self.fail_after {
                return Err("a placa de teste caiu".to_owned());
            }
            Ok(self
                .held
                .replace(job)
                .map(|j| {
                    let mut out = render_cpu(&j);
                    let stamp = [(j.index % 251) as u8, 0, 0, 255];
                    out.program = Arc::new(VideoFrame::solid(FMT.width, FMT.height, stamp));
                    out.yuv = j
                        .yuv
                        .iter()
                        .map(|&(m, f)| (m, Arc::new(YuvFrame::from_rgba(out.variant(m), f))))
                        .collect();
                    out
                })
                .into_iter()
                .collect())
        }
    }

    /// Compositor de teste que anota quem pediu o RGBA em cada quadro.
    struct FlagCompositor(Arc<Mutex<Vec<(bool, bool)>>>);

    impl Compositor for FlagCompositor {
        fn label(&self) -> String {
            "Placa que anota".to_owned()
        }

        fn on_gpu(&self) -> bool {
            true
        }

        fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String> {
            self.0.lock().push((job.rgba_preview, job.rgba_program));
            Ok(vec![render_cpu(&job)])
        }
    }

    /// Saída só de som (como o "Ouvir no computador").
    struct AudioOnlySink;

    impl ProgramSink for AudioOnlySink {
        fn push(&self, _tick: &ProgramTick) {}

        fn wants_video(&self) -> bool {
            false
        }
    }

    #[test]
    fn rgba_is_asked_only_by_who_uses_it() {
        let m = Mixer::start(FMT).expect("mixer");
        let flags = Arc::new(Mutex::new(Vec::new()));
        m.set_compositor(Some(Box::new(FlagCompositor(Arc::clone(&flags)))));
        assert!(wait_until(|| m.compositor().on_gpu));
        let last = || flags.lock().last().copied();
        // Logo depois de abrir, os dois vêm (quem olha de cara recebe).
        assert!(wait_until(|| last() == Some((true, true))));
        // Ninguém lendo por mais de um segundo: nenhum dos dois.
        thread::sleep(WANTED + Duration::from_millis(300));
        assert!(wait_until(|| last() == Some((false, false))));

        // Ler o Program (a tela no OpenGL, a foto) pede só ele.
        m.program_frame();
        assert!(wait_until(|| last() == Some((false, true))));
        m.preview_frame();
        assert!(wait_until(|| last() == Some((true, true))));
        thread::sleep(WANTED + Duration::from_millis(300));
        assert!(wait_until(|| last() == Some((false, false))));

        // Só som ou só YUV: o Program fica na placa.
        let audio = m.add_sink(Arc::new(AudioOnlySink));
        let nv12 = YuvFormat::new(YuvLayout::Nv12, YuvMatrix::Bt709);
        let encoder = m.add_sink(Arc::new(YuvSink(nv12, Mutex::new(Vec::new()))));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(last(), Some((false, false)));
        // Uma saída em RGBA (gravação no processador, vertical) pede o Program.
        let rgba = m.add_sink(Arc::new(CollectSink(Mutex::new(Vec::new()))));
        assert!(wait_until(|| last() == Some((false, true))));
        m.remove_sink(rgba);
        assert!(wait_until(|| last() == Some((false, false))));
        m.remove_sink(audio);
        m.remove_sink(encoder);

        // A foto espera um quadro lido de verdade.
        let asked = flags.lock().len();
        let photo = m.program_snapshot(Duration::from_secs(2));
        assert!(photo.is_some());
        assert!(
            flags.lock()[asked..].iter().any(|(_, program)| *program),
            "a foto tem de pedir o Program"
        );
    }

    /// O que um quadro pediu: o Program em RGBA, as variantes e as verticais.
    type Asked = (bool, Vec<u8>, Vec<u8>);

    /// Placa de teste que desenha as verticais pedidas (uma prévia cinza) e
    /// anota o que cada quadro pediu.
    struct VerticalCompositor(Arc<Mutex<Vec<Asked>>>);

    impl Compositor for VerticalCompositor {
        fn label(&self) -> String {
            "Placa da vertical".to_owned()
        }

        fn on_gpu(&self) -> bool {
            true
        }

        fn render(&mut self, job: FrameJob) -> Result<Vec<FrameOutput>, String> {
            let keys = job.verticals.iter().map(|(k, _)| *k).collect();
            self.0
                .lock()
                .push((job.rgba_program, job.variants.clone(), keys));
            let mut out = render_cpu(&job);
            out.verticals = job
                .verticals
                .iter()
                .map(|(_, v)| {
                    let (w, h) = v.preview.unwrap_or((2, 2));
                    Some(Arc::new(VerticalFrame {
                        preview: Some(Arc::new(VideoFrame::solid(w, h, [9, 9, 9, 255]))),
                        ..VerticalFrame::default()
                    }))
                })
                .collect();
            Ok(vec![out])
        }
    }

    /// A saída vertical da engine: pede a vertical à placa.
    struct VerticalSink(Arc<crate::VerticalJob>, Mutex<Vec<ProgramTick>>);

    impl ProgramSink for VerticalSink {
        fn push(&self, tick: &ProgramTick) {
            self.1.lock().push(tick.clone());
        }

        fn vertical(&self) -> Option<Arc<crate::VerticalJob>> {
            Some(Arc::clone(&self.0))
        }
    }

    #[test]
    fn vertical_sink_gets_the_vertical_drawn_on_the_gpu() {
        let m = Mixer::start(FMT).expect("mixer");
        let (a, logo) = (InputId::from_raw(1), InputId::from_raw(2));
        m.add_source(a, source(RED));
        m.add_source(logo, source(BLUE));
        m.set_preview(Some(a));
        m.cut();
        m.overlay_in(0, logo);
        let asked = Arc::new(Mutex::new(Vec::new()));
        m.set_compositor(Some(Box::new(VerticalCompositor(Arc::clone(&asked)))));
        assert!(wait_until(|| m.compositor().on_gpu));

        // A vertical sem a camada 1 (máscara 0): a placa desenha dela.
        let job = Arc::new(crate::VerticalJob {
            width: 18,
            height: 32,
            look: sintonia_core::vertical::VerticalSettings::default(),
            art: None,
            yuv: Vec::new(),
            rgba: false,
            preview: Some((9, 16)),
        });
        let sink = Arc::new(VerticalSink(job, Mutex::new(Vec::new())));
        let id = m.add_sink_with_overlays(sink.clone(), 0);
        thread::sleep(WANTED + Duration::from_millis(300));
        assert!(wait_until(|| sink.1.lock().len() >= 3));
        let tick = sink.1.lock().last().cloned().expect("quadro");
        let preview = tick
            .vertical
            .as_ref()
            .and_then(|v| v.preview.clone())
            .expect("vertical da placa");
        assert_eq!((preview.width(), preview.height()), (9, 16));
        // Nem o Program em RGBA nem a versão sem a camada 1 voltam da placa.
        let (rgba, variants, keys) = asked.lock().last().cloned().expect("pedido");
        assert!(!rgba, "a vertical na placa não pede o Program em RGBA");
        assert!(
            variants.is_empty(),
            "nem a versão sem camadas: {variants:?}"
        );
        assert_eq!(keys, vec![0]);

        // No processador: a vertical não vai para a placa e a saída recebe o
        // RGBA da combinação dela (sem a camada 1).
        m.set_compositor(None);
        assert!(wait_until(|| !m.compositor().on_gpu));
        let seen = sink.1.lock().len();
        assert!(wait_until(|| sink.1.lock().len() >= seen + 3));
        let tick = sink.1.lock().last().cloned().expect("quadro");
        assert!(tick.vertical.is_none());
        assert_eq!(tick.video.pixel(0, 0), Some(RED));
        m.remove_sink(id);
    }

    /// Uma entrada no ar com som chegando em tempo real (o buffer guarda só
    /// meio segundo: num CI lento, áudio posto de uma vez acaba antes).
    fn on_air_with_audio(m: &Mixer, feeding: &Arc<AtomicBool>) -> thread::JoinHandle<()> {
        let a = InputId::from_raw(1);
        let src = source(RED);
        let feeder = feed_live_audio(&src, 0.5, feeding);
        m.add_source(a, src);
        m.set_preview(Some(a));
        m.cut();
        feeder
    }

    #[test]
    fn late_compositor_delivers_each_frame_with_its_own_audio() {
        let m = Mixer::start(FMT).expect("mixer");
        let feeding = Arc::new(AtomicBool::new(true));
        let feeder = on_air_with_audio(&m, &feeding);
        m.set_compositor(Some(Box::new(LateCompositor {
            held: None,
            calls: 0,
            fail_after: u64::MAX,
        })));
        assert!(wait_until(|| m.compositor().on_gpu));
        assert_eq!(m.compositor().label, "Placa de teste");

        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let nv12 = YuvFormat::new(YuvLayout::Nv12, YuvMatrix::Bt709);
        let uyvy = YuvFormat::new(YuvLayout::Uyvy, YuvMatrix::Bt601);
        let encoder = Arc::new(YuvSink(nv12, Mutex::new(Vec::new())));
        let ndi = Arc::new(YuvSink(uyvy, Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        let enc_id = m.add_sink(encoder.clone());
        let ndi_id = m.add_sink(ndi.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 10
            && encoder.1.lock().len() >= 3
            && ndi.1.lock().len() >= 3));
        m.remove_sink(id);
        m.remove_sink(enc_id);
        m.remove_sink(ndi_id);
        // Cada saída que pede YUV recebe a mesma imagem no formato dela; a
        // outra, não.
        for out in [&encoder, &ndi] {
            let c = out.0.matrix.coefficients();
            for t in out.1.lock().iter() {
                let yuv = t.yuv.as_ref().expect("YUV da placa");
                assert_eq!(yuv.format(), out.0);
                let [r, g, b, _] = t.video.pixel(0, 0).expect("pixel");
                assert_eq!(
                    yuv.luma_at(0, 0),
                    Some(sintonia_core::yuv::luma(&c, [r, g, b], 8))
                );
            }
        }
        let ticks = sink.0.lock();
        assert!(ticks.iter().all(|t| t.yuv.is_none()));
        for w in ticks.windows(2) {
            assert!(w[1].index > w[0].index, "índices em ordem");
        }
        for t in ticks.iter() {
            // O vídeo é o do quadro do tique, não o do anterior.
            assert_eq!(
                t.video.pixel(0, 0),
                Some([(t.index % 251) as u8, 0, 0, 255])
            );
            assert_eq!(t.pts, FMT.pts_of(t.index));
            assert_eq!(t.audio.len(), 480 * 2);
        }
        let last = ticks.last().expect("ticks");
        assert!(last.audio.iter().all(|s| (*s - 0.5).abs() < 1e-6));
        drop(ticks);
        feeding.store(false, Ordering::Relaxed);
        feeder.join().expect("áudio");
    }

    #[test]
    fn inputs_learn_where_the_mixer_draws() {
        let m = Mixer::start(FMT).expect("mixer");
        let (a, b) = (InputId::from_raw(7), InputId::from_raw(8));
        let early = source(RED);
        m.add_source(a, early.clone());
        assert!(!early.mixer_on_gpu());
        m.set_compositor(Some(Box::new(LateCompositor {
            held: None,
            calls: 0,
            fail_after: 60,
        })));
        assert!(wait_until(|| early.mixer_on_gpu()), "entrada avisada");
        let late = source(RED);
        m.add_source(b, late.clone());
        assert!(late.mixer_on_gpu(), "entrada nova já sabe");
        // A placa desenha o que está no ar sem pedir RGBA à entrada.
        m.set_preview(Some(a));
        m.cut();
        thread::sleep(Duration::from_millis(200));
        let hold = Duration::from_secs(10);
        assert!(!early.video.rgba_wanted_within(hold));
        // O MultiCorder (entrada crua) pede RGBA.
        let raw = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let raw_id = m.add_input_sink(b, raw.clone());
        assert!(wait_until(|| late.video.rgba_wanted_within(hold)));
        m.remove_sink(raw_id);
        // A placa caiu: o mixer volta ao processador e avisa as entradas.
        assert!(wait_until(|| m.compositor().failure.is_some()));
        assert!(wait_until(|| !early.mixer_on_gpu() && !late.mixer_on_gpu()));
    }

    #[test]
    fn failing_compositor_falls_back_to_the_processor() {
        let m = Mixer::start(FMT).expect("mixer");
        let feeding = Arc::new(AtomicBool::new(true));
        let feeder = on_air_with_audio(&m, &feeding);
        m.set_compositor(Some(Box::new(LateCompositor {
            held: None,
            calls: 0,
            fail_after: 5,
        })));
        assert!(wait_until(|| m.compositor().failure.is_some()));
        let info = m.compositor();
        assert!(!info.on_gpu);
        assert_eq!(info.label, "Processador");
        assert_eq!(info.failure.as_deref(), Some("a placa de teste caiu"));

        // O ar continua, desenhado no processador.
        let sink = Arc::new(CollectSink(Mutex::new(Vec::new())));
        let id = m.add_sink(sink.clone());
        assert!(wait_until(|| sink.0.lock().len() >= 5));
        m.remove_sink(id);
        assert_eq!(
            sink.0.lock().last().and_then(|t| t.video.pixel(0, 0)),
            Some(RED)
        );

        // Escolher a placa de novo limpa o aviso.
        m.set_compositor(None);
        assert!(wait_until(|| m.compositor().failure.is_none()));
        feeding.store(false, Ordering::Relaxed);
        feeder.join().expect("áudio");
    }
}
