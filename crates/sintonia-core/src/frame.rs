//! Quadros de vídeo RGBA e a "caixa de correio" do quadro mais recente.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;

use crate::error::{CoreError, CoreResult};

/// Bytes emprestados de quem produziu o quadro (ex.: o buffer do GStreamer):
/// ficam vivos enquanto o quadro existir, sem cópia.
pub type SharedBytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// Onde ficam os bytes de um quadro.
#[derive(Clone)]
enum Bytes {
    Owned(Vec<u8>),
    /// Emprestados: 1080p RGBA são 8 MB por quadro, 30 vezes por segundo por
    /// entrada — copiar isso custa memória e processador.
    Shared(SharedBytes),
}

impl Bytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Owned(v) => v,
            Self::Shared(s) => (**s).as_ref(),
        }
    }
}

/// Quadro de vídeo RGBA8 (4 bytes por pixel, sem padding entre linhas).
///
/// Quadros são imutáveis e circulam como `Arc<VideoFrame>`, de modo que
/// preview, program, UI e saídas compartilham o mesmo buffer sem cópia.
#[derive(Clone)]
pub struct VideoFrame {
    width: u32,
    height: u32,
    data: Bytes,
}

impl PartialEq for VideoFrame {
    fn eq(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height && self.data() == other.data()
    }
}

impl Eq for VideoFrame {}

impl fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VideoFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.data().len())
            .finish()
    }
}

impl VideoFrame {
    /// Cria um quadro validando o tamanho do buffer.
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> CoreResult<Self> {
        let expected = width as usize * height as usize * 4;
        if data.len() != expected {
            return Err(CoreError::InvalidFrameSize {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            data: Bytes::Owned(data),
        })
    }

    /// Cria um quadro sobre bytes emprestados (sem cópia), validando o tamanho.
    pub fn from_shared(width: u32, height: u32, data: SharedBytes) -> CoreResult<Self> {
        let expected = width as usize * height as usize * 4;
        let actual = (*data).as_ref().len();
        if actual != expected {
            return Err(CoreError::InvalidFrameSize { expected, actual });
        }
        Ok(Self {
            width,
            height,
            data: Bytes::Shared(data),
        })
    }

    /// Quadro preenchido com uma única cor RGBA.
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let pixels = width as usize * height as usize;
        let mut data = Vec::with_capacity(pixels * 4);
        for _ in 0..pixels {
            data.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            data: Bytes::Owned(data),
        }
    }

    /// Quadro preto opaco.
    pub fn black(width: u32, height: u32) -> Self {
        Self::solid(width, height, [0, 0, 0, 255])
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Bytes RGBA.
    pub fn data(&self) -> &[u8] {
        self.data.as_slice()
    }

    /// Consome o quadro e devolve o buffer (copia se os bytes eram emprestados).
    pub fn into_data(self) -> Vec<u8> {
        match self.data {
            Bytes::Owned(v) => v,
            Bytes::Shared(s) => (*s).as_ref().to_vec(),
        }
    }

    /// Lê um pixel (para testes e diagnóstico).
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.data().get(i..i + 4).and_then(|p| p.try_into().ok())
    }

    /// Verdadeiro se os dois quadros têm as mesmas dimensões.
    pub fn same_size(&self, other: &Self) -> bool {
        self.width == other.width && self.height == other.height
    }
}

impl AsRef<[u8]> for VideoFrame {
    fn as_ref(&self) -> &[u8] {
        self.data()
    }
}

/// "Caixa de correio" que guarda apenas o quadro mais recente.
///
/// Produtores (pipelines GStreamer, mixer) publicam; consumidores (mixer,
/// UI, saídas) leem quando quiserem. O contador `seq` permite que a UI só
/// envie uma textura nova para a GPU quando o quadro realmente mudou.
#[derive(Default)]
pub struct FrameSlot {
    frame: Mutex<Option<Arc<VideoFrame>>>,
    seq: AtomicU64,
}

impl fmt::Debug for FrameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FrameSlot")
            .field("seq", &self.seq())
            .finish_non_exhaustive()
    }
}

impl FrameSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Publica um novo quadro.
    pub fn publish(&self, frame: Arc<VideoFrame>) {
        *self.frame.lock() = Some(frame);
        self.seq.fetch_add(1, Ordering::Release);
    }

    /// Quadro mais recente, se houver.
    pub fn latest(&self) -> Option<Arc<VideoFrame>> {
        self.frame.lock().clone()
    }

    /// Quadro mais recente junto com o número de sequência.
    pub fn latest_with_seq(&self) -> Option<(u64, Arc<VideoFrame>)> {
        let guard = self.frame.lock();
        guard
            .as_ref()
            .map(|f| (self.seq.load(Ordering::Acquire), Arc::clone(f)))
    }

    /// Número de quadros publicados até agora.
    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Remove o quadro atual.
    pub fn clear(&self) {
        *self.frame.lock() = None;
        self.seq.fetch_add(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_validates_size() {
        assert!(VideoFrame::new(2, 2, vec![0; 16]).is_ok());
        assert!(VideoFrame::new(2, 2, vec![0; 15]).is_err());
    }

    #[test]
    fn shared_bytes_without_copy() {
        let bytes: SharedBytes = Arc::new(vec![7u8; 16]);
        let f = VideoFrame::from_shared(2, 2, Arc::clone(&bytes)).expect("tamanho certo");
        assert_eq!(f.pixel(1, 1), Some([7, 7, 7, 7]));
        assert_eq!(f.data().as_ptr(), (*bytes).as_ref().as_ptr(), "sem cópia");
        assert_eq!(f, VideoFrame::solid(2, 2, [7, 7, 7, 7]));
        assert_eq!(f.into_data(), vec![7u8; 16]);
        assert!(VideoFrame::from_shared(2, 2, Arc::new(vec![0u8; 12])).is_err());
    }

    #[test]
    fn solid_and_pixel() {
        let f = VideoFrame::solid(4, 2, [1, 2, 3, 4]);
        assert_eq!(f.pixel(3, 1), Some([1, 2, 3, 4]));
        assert_eq!(f.pixel(4, 0), None);
    }

    #[test]
    fn slot_tracks_sequence() {
        let slot = FrameSlot::new();
        assert!(slot.latest().is_none());
        slot.publish(Arc::new(VideoFrame::black(2, 2)));
        slot.publish(Arc::new(VideoFrame::black(2, 2)));
        let (seq, frame) = slot.latest_with_seq().expect("quadro publicado");
        assert_eq!(seq, 2);
        assert_eq!(frame.width(), 2);
        slot.clear();
        assert!(slot.latest().is_none());
    }
}
