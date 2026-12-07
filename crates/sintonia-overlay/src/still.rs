//! Prévia de um modelo (parado, já todo na tela) desenhada fora da thread da UI.
//! Com camada Entrada, a prévia se redesenha sozinha algumas vezes por segundo
//! para mostrar o vídeo ao vivo.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use chrono::Local;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use sintonia_core::FrameSlot;
use sintonia_core::overlay::OverlayModel;

use crate::feeds::InputFeeds;
use crate::render::{Phase, Renderer};

/// Com vídeo ao vivo no modelo: redesenho a cada 100 ms (10 por segundo).
const LIVE_EVERY: Duration = Duration::from_millis(100);

type Request = (OverlayModel, HashMap<String, String>);

/// Desenha pedidos de prévia numa thread própria; só o pedido mais recente conta.
pub struct StillRenderer {
    tx: Option<Sender<Request>>,
    slot: Arc<FrameSlot>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for StillRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StillRenderer").finish_non_exhaustive()
    }
}

impl StillRenderer {
    pub fn start(width: u32, height: u32, feeds: Arc<InputFeeds>) -> std::io::Result<Self> {
        let (tx, rx) = crossbeam_channel::unbounded::<Request>();
        let slot = Arc::new(FrameSlot::new());
        let out = Arc::clone(&slot);
        let renderer = Renderer::new(width, height)
            .with_feeds(feeds)
            .with_placeholders();
        let thread = thread::Builder::new()
            .name("sintonia-overlay-previa".into())
            .spawn(move || run(&rx, &out, renderer))?;
        Ok(Self {
            tx: Some(tx),
            slot,
            thread: Some(thread),
        })
    }

    /// Pede o desenho de `model` com `values` (não espera).
    pub fn request(&self, model: OverlayModel, values: HashMap<String, String>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send((model, values));
        }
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

fn run(rx: &Receiver<Request>, slot: &FrameSlot, mut renderer: Renderer) {
    let mut last: Option<Request> = None;
    loop {
        let live = last.as_ref().is_some_and(|(m, _)| m.has_input_layers());
        let next = if live {
            rx.recv_timeout(LIVE_EVERY)
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(mut req) => {
                // Vários pedidos em fila (digitação): desenha só o último.
                while let Ok(newer) = rx.try_recv() {
                    req = newer;
                }
                // Imagens podem ter mudado no disco entre uma edição e outra.
                renderer.forget_images();
                last = Some(req);
            }
            // Só o vídeo das camadas Entrada mudou: redesenha o mesmo pedido.
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some((model, values)) = &last {
            let frame =
                renderer.render_frame(model, values, Phase::Hold, Duration::ZERO, &Local::now());
            slot.publish(Arc::new(frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::OverlaySettings;
    use std::time::Instant;

    #[test]
    fn renders_latest_request() {
        let still = StillRenderer::start(160, 90, InputFeeds::new()).expect("prévia");
        let model = OverlaySettings::default().models.remove(0);
        still.request(model, HashMap::new());
        let slot = still.slot();
        let end = Instant::now() + Duration::from_secs(5);
        while slot.latest().is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        let f = slot.latest().expect("quadro da prévia");
        assert_eq!((f.width(), f.height()), (160, 90));
        assert!(f.data().chunks_exact(4).any(|p| p[3] == 255));
    }
}
