//! Quadros das entradas para as camadas **Entrada** dos modelos do Composer
//! (câmeras lado a lado, câmera num canto de um grafismo…).
//!
//! A engine publica aqui o quadro de cada entrada pelo **número** dela (1 = a
//! primeira); quem desenha um modelo (a thread do título e a prévia do
//! Composer) só lê. O lock é segurado por microssegundos e nunca junto com
//! outro, então não trava nem a engine nem o desenho.

use std::hash::{DefaultHasher, Hash, Hasher};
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

    /// Marca do vídeo das entradas `numbers` agora: muda quando qualquer uma
    /// recebe quadro novo (ou a lista de entradas muda). Igual = nada a
    /// redesenhar nas camadas Entrada.
    pub fn stamp(&self, numbers: impl IntoIterator<Item = u32>) -> u64 {
        let slots = self.slots.read();
        let mut h = DefaultHasher::new();
        for n in numbers {
            let slot = usize::try_from(n)
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|i| slots.get(i))
                .and_then(Option::as_ref);
            (n, slot.map(|s| (Arc::as_ptr(s) as usize, s.seq()))).hash(&mut h);
        }
        h.finish()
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

        // A marca só muda com quadro novo.
        let before = feeds.stamp([2]);
        assert_eq!(feeds.stamp([2]), before);
        slot.publish(Arc::new(VideoFrame::solid(4, 2, [1, 2, 3, 255])));
        assert_ne!(feeds.stamp([2]), before);
    }
}
