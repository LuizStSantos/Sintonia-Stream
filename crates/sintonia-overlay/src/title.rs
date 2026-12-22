//! Entrada de título: um modelo do Composer desenhado numa thread própria,
//! publicado como qualquer entrada (Preview, Output e camadas de overlay).
//!
//! Fica sempre visível (parado) para a miniatura e o Preview; ao entrar numa
//! camada de overlay ou no Output as camadas do modelo fazem a animação de
//! entrada, e ao sair de uma camada, a de saída.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Local;
use parking_lot::Mutex;
use sintonia_core::overlay::OverlayModel;
use sintonia_core::{FrameSlot, VideoFormat, VideoFrame};

use crate::feeds::InputFeeds;
use crate::render::{
    Phase, Renderer, clock_key, has_scroll, in_duration, input_stamp, out_duration,
};

/// Largura da miniatura da lista de entradas.
const THUMB_WIDTH: u32 = 320;
/// Miniatura no máximo a cada 100 ms.
const THUMB_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Hold,
    In(Instant),
    Out(Instant),
    /// Saiu (transparente) até mostrar de novo.
    Hidden,
}

struct Control {
    model: OverlayModel,
    values: HashMap<String, String>,
    stage: Stage,
    dirty: bool,
}

struct Shared {
    slot: Arc<FrameSlot>,
    thumb: Arc<FrameSlot>,
    control: Mutex<Control>,
    running: AtomicBool,
}

/// Um título (modelo do Composer + textos) que se comporta como uma entrada.
pub struct TitleInput {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for TitleInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TitleInput").finish_non_exhaustive()
    }
}

impl TitleInput {
    /// `feeds`: o vídeo das entradas, para as camadas Entrada do modelo.
    pub fn start(
        format: VideoFormat,
        model: OverlayModel,
        values: HashMap<String, String>,
        feeds: Arc<InputFeeds>,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            slot: Arc::new(FrameSlot::new()),
            thumb: Arc::new(FrameSlot::new()),
            control: Mutex::new(Control {
                model,
                values,
                stage: Stage::Hold,
                dirty: true,
            }),
            running: AtomicBool::new(true),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("sintonia-titulo".into())
            .spawn(move || run(&thread_shared, format, feeds))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Quadros do título (o mixer lê daqui).
    pub fn slot(&self) -> Arc<FrameSlot> {
        Arc::clone(&self.shared.slot)
    }

    /// Miniatura para a lista de entradas.
    pub fn thumbnail(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.shared.thumb.latest_with_seq()
    }

    pub fn model(&self) -> OverlayModel {
        self.shared.control.lock().model.clone()
    }

    pub fn values(&self) -> HashMap<String, String> {
        self.shared.control.lock().values.clone()
    }

    /// Troca os textos na hora (sem animar), como o "Ao vivo" do Editor de título.
    pub fn set_values(&self, values: HashMap<String, String>) {
        let mut c = self.shared.control.lock();
        if c.values != values {
            c.values = values;
            c.dirty = true;
        }
    }

    /// O modelo foi alterado no Composer.
    pub fn set_model(&self, model: OverlayModel) {
        let mut c = self.shared.control.lock();
        if c.model != model {
            c.model = model;
            c.dirty = true;
        }
    }

    /// Animação de entrada (ao entrar numa camada de overlay ou no Output).
    pub fn play_in(&self) {
        self.shared.control.lock().stage = Stage::In(Instant::now());
    }

    /// Animação de saída; termina transparente.
    pub fn play_out(&self) {
        let mut c = self.shared.control.lock();
        if !matches!(c.stage, Stage::Out(_) | Stage::Hidden) {
            c.stage = Stage::Out(Instant::now());
        }
    }

    /// Saindo (animação de saída) ou já transparente.
    pub fn is_out(&self) -> bool {
        matches!(
            self.shared.control.lock().stage,
            Stage::Out(_) | Stage::Hidden
        )
    }

    /// Volta a mostrar o título inteiro, parado.
    pub fn show(&self) {
        let mut c = self.shared.control.lock();
        c.stage = Stage::Hold;
        c.dirty = true;
    }

    /// Quanto dura a animação de saída do modelo atual.
    pub fn out_duration(&self) -> Duration {
        out_duration(&self.shared.control.lock().model)
    }
}

impl Drop for TitleInput {
    fn drop(&mut self) {
        self.shared.running.store(false, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(shared: &Shared, format: VideoFormat, feeds: Arc<InputFeeds>) {
    let mut renderer = Renderer::new(format.width, format.height).with_feeds(Arc::clone(&feeds));
    let frame = format.frame_duration().max(Duration::from_millis(10));
    let started = Instant::now();
    let mut last_clock = String::new();
    let mut last_inputs = 0u64;
    let mut last_thumb: Option<Instant> = None;
    let mut next_tick = Instant::now();
    while shared.running.load(Ordering::Acquire) {
        let now = Instant::now();
        let work = {
            let mut c = shared.control.lock();
            match c.stage {
                Stage::In(t0) if now.duration_since(t0) >= in_duration(&c.model) => {
                    c.stage = Stage::Hold;
                    c.dirty = true;
                }
                Stage::Out(t0) if now.duration_since(t0) >= out_duration(&c.model) => {
                    c.stage = Stage::Hidden;
                    c.dirty = true;
                }
                _ => {}
            }
            let phase = match c.stage {
                Stage::In(t0) => Some(Phase::In(now.duration_since(t0))),
                Stage::Hold => Some(Phase::Hold),
                Stage::Out(t0) => Some(Phase::Out(now.duration_since(t0))),
                Stage::Hidden => None,
            };
            let clock = clock_key(&c.model, &Local::now());
            let animating = matches!(c.stage, Stage::In(_) | Stage::Out(_));
            // Camadas Entrada: só quando chega quadro novo de alguma (câmera
            // mais lenta que o projeto, VT pausado, imagem: nada a refazer).
            let inputs = input_stamp(&c.model, &feeds);
            let need = c.dirty
                || animating
                || (phase.is_some()
                    && (has_scroll(&c.model) || inputs != last_inputs || clock != last_clock));
            c.dirty = false;
            last_clock = clock;
            last_inputs = inputs;
            need.then(|| (c.model.clone(), c.values.clone(), phase))
        };
        if let Some((model, values, phase)) = work {
            let f = match phase {
                Some(phase) => renderer.render_frame(
                    &model,
                    &values,
                    phase,
                    now.duration_since(started),
                    &Local::now(),
                ),
                None => VideoFrame::solid(format.width, format.height, [0, 0, 0, 0]),
            };
            let f = Arc::new(f);
            if last_thumb.is_none_or(|t| t.elapsed() >= THUMB_EVERY) {
                last_thumb = Some(Instant::now());
                shared.thumb.publish(Arc::new(thumbnail(&f)));
            }
            shared.slot.publish(f);
        }
        next_tick += frame;
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
    }
}

/// Miniatura por amostragem simples (vizinho mais próximo).
fn thumbnail(f: &VideoFrame) -> VideoFrame {
    let (w, h) = (f.width().max(1), f.height().max(1));
    let tw = THUMB_WIDTH.min(w);
    let th = (h * tw / w).max(1);
    let mut data = Vec::with_capacity((tw * th * 4) as usize);
    let src = f.data();
    for y in 0..th {
        let sy = (y * h / th) as usize;
        for x in 0..tw {
            let sx = (x * w / tw) as usize;
            let i = (sy * w as usize + sx) * 4;
            data.extend_from_slice(src.get(i..i + 4).unwrap_or(&[0, 0, 0, 0]));
        }
    }
    VideoFrame::new(tw, th, data).unwrap_or_else(|_| VideoFrame::black(tw, th))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::OverlaySettings;

    const FMT: VideoFormat = VideoFormat::new(160, 90, 50, 1);

    fn wait(mut cond: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn opaque(slot: &FrameSlot) -> usize {
        slot.latest()
            .map(|f| f.data().chunks_exact(4).filter(|p| p[3] > 0).count())
            .unwrap_or(0)
    }

    #[test]
    fn shows_still_then_animates_out_and_back() {
        let model = OverlaySettings::default().models.remove(0);
        let mut values = HashMap::new();
        values.insert("nome".to_owned(), "Ana".to_owned());
        let title = TitleInput::start(FMT, model, values, InputFeeds::new()).expect("título");
        let slot = title.slot();
        assert!(wait(|| opaque(&slot) > 500), "aparece parado");
        assert!(wait(|| title.thumbnail().is_some()));
        title.play_out();
        assert!(wait(|| opaque(&slot) == 0), "some depois da saída");
        title.play_in();
        assert!(wait(|| opaque(&slot) > 500), "volta com a entrada");
        title.set_values(HashMap::new());
        assert!(title.values().is_empty());
        assert_eq!(title.out_duration(), Duration::from_millis(400));
    }
}
