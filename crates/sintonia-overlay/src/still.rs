//! Prévia de um modelo (parado, já todo na tela) desenhada fora da thread da UI.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use chrono::Local;
use crossbeam_channel::{Receiver, Sender};
use sintonia_core::FrameSlot;
use sintonia_core::overlay::OverlayModel;

use crate::render::{Phase, Renderer};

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
    pub fn start(width: u32, height: u32) -> std::io::Result<Self> {
        let (tx, rx) = crossbeam_channel::unbounded::<Request>();
        let slot = Arc::new(FrameSlot::new());
        let out = Arc::clone(&slot);
        let thread = thread::Builder::new()
            .name("sintonia-overlay-previa".into())
            .spawn(move || run(&rx, &out, width, height))?;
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

fn run(rx: &Receiver<Request>, slot: &FrameSlot, width: u32, height: u32) {
    let mut renderer = Renderer::new(width, height);
    while let Ok(mut req) = rx.recv() {
        // Vários pedidos em fila (digitação): desenha só o último.
        while let Ok(newer) = rx.try_recv() {
            req = newer;
        }
        let (model, values) = req;
        // Imagens podem ter mudado no disco entre uma edição e outra.
        renderer.forget_images();
        let frame =
            renderer.render_frame(&model, &values, Phase::Hold, Duration::ZERO, &Local::now());
        slot.publish(Arc::new(frame));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sintonia_core::overlay::OverlaySettings;
    use std::time::Instant;

    #[test]
    fn renders_latest_request() {
        let still = StillRenderer::start(160, 90).expect("prévia");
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
