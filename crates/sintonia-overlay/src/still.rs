//! Prévia de um modelo (a tela do Composer) desenhada fora da thread da UI.
//!
//! Parada, mostra o modelo já todo na tela. "Tocar" faz como numa camada de
//! overlay: animação de entrada, alguns segundos no ar, animação de saída e,
//! com "repetir", começa de novo. Texto correndo e relógio se mexem sozinhos;
//! camadas Entrada mostram o vídeo ao vivo.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use sintonia_core::overlay::{OverlayModel, ScrollDirection};
use sintonia_core::{FrameSlot, VideoFrame};

use crate::feeds::InputFeeds;
use crate::render::{Phase, Renderer, clock_key, has_motion, in_duration, out_duration};

/// Só vídeo ao vivo ou relógio no modelo: confere a cada 100 ms.
const LIVE_EVERY: Duration = Duration::from_millis(100);
/// Animação tocando ou texto correndo: ~30 quadros por segundo.
const MOTION_EVERY: Duration = Duration::from_millis(33);
/// Quanto o título fica parado no ar entre a entrada e a saída ao tocar.
pub const PLAY_HOLD: Duration = Duration::from_secs(2);
/// Transparente depois da saída, antes de voltar (ou de repetir).
const PLAY_GAP: Duration = Duration::from_millis(700);

enum Msg {
    Draw(OverlayModel, HashMap<String, String>),
    Play {
        repeat: bool,
    },
    Stop,
    /// O Composer fechou: para de redesenhar até o próximo pedido.
    Idle,
}

/// Onde a prévia está ao tocar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Still,
    In(Instant),
    Hold(Instant),
    Out(Instant),
    Gap(Instant),
}

/// Desenha pedidos de prévia numa thread própria; só o pedido mais recente conta.
pub struct StillRenderer {
    tx: Option<Sender<Msg>>,
    slot: Arc<FrameSlot>,
    playing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for StillRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StillRenderer").finish_non_exhaustive()
    }
}

impl StillRenderer {
    pub fn start(width: u32, height: u32, feeds: Arc<InputFeeds>) -> std::io::Result<Self> {
        let (tx, rx) = crossbeam_channel::unbounded::<Msg>();
        let slot = Arc::new(FrameSlot::new());
        let playing = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            slot: Arc::clone(&slot),
            playing: Arc::clone(&playing),
            renderer: Renderer::new(width, height)
                .with_feeds(feeds)
                .with_placeholders(),
            last: None,
            stage: Stage::Still,
            repeat: false,
            started: Instant::now(),
            clock: String::new(),
        };
        let thread = thread::Builder::new()
            .name("sintonia-overlay-previa".into())
            .spawn(move || worker.run(&rx))?;
        Ok(Self {
            tx: Some(tx),
            slot,
            playing,
            thread: Some(thread),
        })
    }

    fn send(&self, msg: Msg) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(msg);
        }
    }

    /// Pede o desenho de `model` com `values` (não espera). Tocando, a
    /// animação segue com o modelo novo.
    pub fn request(&self, model: OverlayModel, values: HashMap<String, String>) {
        self.send(Msg::Draw(model, values));
    }

    /// Toca a animação: entrada, [`PLAY_HOLD`] no ar e saída; `repeat`
    /// recomeça sozinho até [`Self::stop`]. Já tocando, só troca o `repeat`.
    pub fn play(&self, repeat: bool) {
        // Já marca aqui: a interface mostra "Parar" no mesmo quadro.
        self.playing.store(true, Ordering::Release);
        self.send(Msg::Play { repeat });
    }

    /// Para de tocar e volta à prévia parada.
    pub fn stop(&self) {
        self.playing.store(false, Ordering::Release);
        self.send(Msg::Stop);
    }

    /// Tocando a animação agora.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    /// Ninguém olhando (Composer fechado): para de redesenhar.
    pub fn idle(&self) {
        self.playing.store(false, Ordering::Release);
        self.send(Msg::Idle);
    }

    /// Onde a prévia aparece.
    pub fn slot(&self) -> Arc<FrameSlot> {
        Arc::clone(&self.slot)
    }
}

impl Drop for StillRenderer {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Worker {
    slot: Arc<FrameSlot>,
    playing: Arc<AtomicBool>,
    renderer: Renderer,
    last: Option<(OverlayModel, HashMap<String, String>)>,
    stage: Stage,
    repeat: bool,
    started: Instant,
    clock: String,
}

impl Worker {
    fn run(mut self, rx: &Receiver<Msg>) {
        loop {
            let next = match self.wait() {
                Some(every) => rx.recv_timeout(every),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let mut redraw = match next {
                Ok(msg) => {
                    self.handle(msg);
                    // Vários pedidos em fila (digitação): vale o último.
                    while let Ok(newer) = rx.try_recv() {
                        self.handle(newer);
                    }
                    true
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let Some((model, values)) = self.last.take() else {
                self.playing.store(false, Ordering::Release);
                continue;
            };
            let now = Instant::now();
            let was = self.stage;
            let phase = self.advance(&model, now);
            self.playing
                .store(self.stage != Stage::Still, Ordering::Release);
            let clock = clock_key(&model, &Local::now());
            // Acabou de parar: desenha uma última vez, inteiro.
            redraw |= was != Stage::Still || has_motion(&model) || clock != self.clock;
            self.clock = clock;
            if !redraw {
                self.last = Some((model, values));
                continue;
            }
            let frame = match phase {
                Some(phase) => self.renderer.render_frame(
                    &model,
                    &values,
                    phase,
                    now.duration_since(self.started),
                    &Local::now(),
                ),
                None => {
                    let (w, h) = self.renderer.size();
                    VideoFrame::solid(w, h, [0, 0, 0, 0])
                }
            };
            self.slot.publish(Arc::new(frame));
            self.last = Some((model, values));
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Draw(model, values) => {
                // Imagens podem ter mudado no disco entre uma edição e outra.
                self.renderer.forget_images();
                self.last = Some((model, values));
            }
            Msg::Play { repeat } => {
                self.repeat = repeat;
                // Já tocando: só troca o "repetir" (termina a volta atual).
                if self.stage == Stage::Still {
                    self.stage = Stage::In(Instant::now());
                }
            }
            Msg::Stop => self.stage = Stage::Still,
            Msg::Idle => {
                self.stage = Stage::Still;
                self.last = None;
            }
        }
    }

    /// Quanto esperar por um pedido antes de redesenhar sozinho (`None` = só
    /// com pedido novo).
    fn wait(&self) -> Option<Duration> {
        let (model, _) = self.last.as_ref()?;
        let moving = self.stage != Stage::Still
            || model
                .layers
                .iter()
                .any(|l| l.visible && l.scroll != ScrollDirection::Static);
        if moving {
            Some(MOTION_EVERY)
        } else if model.has_input_layers() || !clock_key(model, &Local::now()).is_empty() {
            Some(LIVE_EVERY)
        } else {
            None
        }
    }

    /// Avança a animação até `now` e diz o que desenhar (`None` = nada, só
    /// transparente).
    fn advance(&mut self, model: &OverlayModel, now: Instant) -> Option<Phase> {
        // Cada volta dura pelo menos PLAY_HOLD: o laço sempre termina.
        loop {
            self.stage = match self.stage {
                Stage::Still => return Some(Phase::Hold),
                Stage::In(t0) => {
                    let d = in_duration(model);
                    if now.duration_since(t0) < d {
                        return Some(Phase::In(now.duration_since(t0)));
                    }
                    Stage::Hold(t0 + d)
                }
                Stage::Hold(t0) => {
                    if now.duration_since(t0) < PLAY_HOLD {
                        return Some(Phase::Hold);
                    }
                    Stage::Out(t0 + PLAY_HOLD)
                }
                Stage::Out(t0) => {
                    let d = out_duration(model);
                    if now.duration_since(t0) < d {
                        return Some(Phase::Out(now.duration_since(t0)));
                    }
                    Stage::Gap(t0 + d)
                }
                Stage::Gap(t0) => {
                    if now.duration_since(t0) < PLAY_GAP {
                        return None;
                    }
                    if self.repeat {
                        Stage::In(t0 + PLAY_GAP)
                    } else {
                        Stage::Still
                    }
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::{Animation, OverlaySettings};

    fn wait(mut cond: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn opaque(f: &VideoFrame) -> usize {
        f.data().chunks_exact(4).filter(|p| p[3] == 255).count()
    }

    #[test]
    fn renders_latest_request() {
        let still = StillRenderer::start(160, 90, InputFeeds::new()).expect("prévia");
        let model = OverlaySettings::default().models.remove(0);
        still.request(model, HashMap::new());
        let slot = still.slot();
        assert!(wait(|| slot.latest().is_some()), "quadro da prévia");
        let f = slot.latest().expect("quadro da prévia");
        assert_eq!((f.width(), f.height()), (160, 90));
        assert!(opaque(&f) > 0);
    }

    #[test]
    fn play_animates_in_and_out_then_stops() {
        let still = StillRenderer::start(160, 90, InputFeeds::new()).expect("prévia");
        let mut model = OverlaySettings::default().models.remove(0);
        for l in &mut model.layers {
            l.anim_in = Animation::Fade;
            l.anim_out = Animation::Fade;
            l.anim_ms = 300;
            l.delay_ms = 0;
        }
        still.request(model, HashMap::new());
        let slot = still.slot();
        assert!(wait(|| slot.latest().is_some()));
        let full = opaque(&slot.latest().expect("parado"));
        assert!(full > 0);
        still.play(false);
        assert!(still.is_playing());
        // Em algum momento a prévia fica transparente (início da entrada ou
        // depois da saída)...
        assert!(
            wait(|| slot.latest().is_some_and(|f| opaque(&f) == 0)),
            "a animação não apareceu"
        );
        // ...e sem repetir, termina parada e inteira de novo.
        assert!(wait(|| !still.is_playing()), "não parou de tocar");
        assert!(wait(|| slot.latest().is_some_and(|f| opaque(&f) == full)));
    }

    #[test]
    fn stop_and_idle_end_the_animation() {
        let still = StillRenderer::start(160, 90, InputFeeds::new()).expect("prévia");
        let model = OverlaySettings::default().models.remove(0);
        still.request(model, HashMap::new());
        still.play(true);
        assert!(still.is_playing());
        still.stop();
        assert!(!still.is_playing());
        thread::sleep(Duration::from_millis(100));
        assert!(!still.is_playing(), "voltou a tocar depois de parar");
        still.play(true);
        still.idle();
        thread::sleep(Duration::from_millis(100));
        assert!(!still.is_playing());
    }
}
