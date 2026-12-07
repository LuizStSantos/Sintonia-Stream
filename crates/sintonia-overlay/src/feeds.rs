//! Quadros das entradas para as camadas **Entrada** dos modelos do Composer
//! (câmeras lado a lado, câmera num canto de um grafismo…).
//!
//! A engine publica aqui o quadro de cada entrada pelo **número** dela (1 = a
//! primeira); quem desenha um modelo (a thread do título e a prévia do
//! Composer) só lê. O lock é segurado por microssegundos e nunca junto com
//! outro, então não trava nem a engine nem o desenho.

use std::sync::Arc;

use parking_lot::RwLock;
use sintonia_core::{FrameSlot, VideoFrame};

/// Onde as camadas Entrada buscam o vídeo de cada entrada.
#[derive(Debug, Default)]
pub struct InputFeeds {
    /// Índice = número da entrada − 1; `None` = entrada sem vídeo para camadas
    /// (título, áudio).
    slots: RwLock<Vec<Option<Arc<FrameSlot>>>>,
}

impl InputFeeds {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Troca a lista inteira (a engine chama quando as entradas mudam).
    pub fn set(&self, slots: Vec<Option<Arc<FrameSlot>>>) {
        *self.slots.write() = slots;
    }

    /// Último quadro da entrada número `number` (1 = a primeira).
    pub fn frame(&self, number: u32) -> Option<Arc<VideoFrame>> {
        let index = usize::try_from(number).ok()?.checked_sub(1)?;
        let slot = self.slots.read().get(index)?.clone()?;
        slot.latest()
    }

    /// Quantas entradas a lista tem (inclui as sem vídeo).
    pub fn len(&self) -> usize {
        self.slots.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_by_number() {
        let feeds = InputFeeds::new();
        assert!(feeds.frame(1).is_none());
        let slot = Arc::new(FrameSlot::new());
        slot.publish(Arc::new(VideoFrame::solid(4, 2, [9, 8, 7, 255])));
        feeds.set(vec![None, Some(Arc::clone(&slot))]);
        assert!(feeds.frame(0).is_none(), "0 = nenhuma");
        assert!(feeds.frame(1).is_none(), "entrada sem vídeo");
        let f = feeds.frame(2).expect("quadro da entrada 2");
        assert_eq!(f.pixel(0, 0), Some([9, 8, 7, 255]));
        assert!(feeds.frame(3).is_none());
        assert_eq!(feeds.len(), 2);
    }
}
