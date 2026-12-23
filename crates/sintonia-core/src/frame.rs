//! Quadros de vídeo RGBA e a "caixa de correio" do quadro mais recente.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::error::{CoreError, CoreResult};
use crate::source_yuv::SourceYuv;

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
    /// O YUV de origem de uma entrada (mixer na placa): a placa converte; o
    /// RGBA só é calculado no processador se alguém pedir.
    Yuv(Arc<LazyRgba>),
}

/// YUV de origem e o RGBA dele, calculado uma vez, na primeira leitura.
struct LazyRgba {
    source: SourceYuv,
    rgba: OnceLock<Vec<u8>>,
}

impl Bytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Owned(v) => v,
            Self::Shared(s) => (**s).as_ref(),
            Self::Yuv(l) => l.rgba.get_or_init(|| l.source.to_rgba()),
        }
    }
}

/// Quadro de vídeo RGBA8 (4 bytes por pixel, sem padding entre linhas).
///
/// Quadros são imutáveis e circulam como `Arc<VideoFrame>`, de modo que
/// preview, program, UI e saídas compartilham o mesmo buffer sem cópia.
///
/// O quadro de uma entrada pode vir no YUV de origem ([`VideoFrame::from_yuv`]):
/// a placa de vídeo converte direto dele ([`VideoFrame::yuv`]); quem lê os
/// bytes no processador recebe o RGBA, calculado na primeira leitura.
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

    /// Quadro de uma entrada no YUV de origem; o tamanho é o do projeto.
    pub fn from_yuv(source: SourceYuv) -> Self {
        let (width, height) = source.canvas();
        Self {
            width,
            height,
            data: Bytes::Yuv(Arc::new(LazyRgba {
                source,
                rgba: OnceLock::new(),
            })),
        }
    }

    /// O YUV de origem, se o quadro veio assim (a placa converte dele).
    pub fn yuv(&self) -> Option<&SourceYuv> {
        match &self.data {
            Bytes::Yuv(l) => Some(&l.source),
            _ => None,
        }
    }

    /// O RGBA deste quadro YUV já foi calculado no processador (alguém leu
    /// os bytes). Para diagnóstico e testes: com o mixer na placa, não deve.
    pub fn converted_on_cpu(&self) -> bool {
        matches!(&self.data, Bytes::Yuv(l) if l.rgba.get().is_some())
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

    /// Bytes RGBA (de um quadro YUV, calculados aqui na primeira vez).
    pub fn data(&self) -> &[u8] {
        self.data.as_slice()
    }

    /// Consome o quadro e devolve o buffer (copia se os bytes eram emprestados).
    pub fn into_data(self) -> Vec<u8> {
        match self.data {
            Bytes::Owned(v) => v,
            Bytes::Shared(s) => (*s).as_ref().to_vec(),
            Bytes::Yuv(_) => self.data().to_vec(),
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

/// Milissegundos desde o primeiro uso (nunca 0).
fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    let ms = START.get_or_init(Instant::now).elapsed().as_millis();
    u64::try_from(ms).unwrap_or(u64::MAX - 1) + 1
}

/// "Caixa de correio" que guarda apenas o quadro mais recente.
///
/// Produtores (pipelines GStreamer, mixer) publicam; consumidores (mixer,
/// UI, saídas) leem quando quiserem. O contador `seq` permite que a UI só
/// envie uma textura nova para a GPU quando o quadro realmente mudou.
///
/// Leitura com [`FrameSlot::latest`] anota que alguém no processador quer o
/// RGBA (um monitor da entrada aberto, o MultiCorder, uma camada Entrada do
/// Composer): a entrada deixa de mandar o YUV de origem por um tempo
/// ([`FrameSlot::rgba_wanted_within`]). A placa lê com [`FrameSlot::peek`].
#[derive(Default)]
pub struct FrameSlot {
    frame: Mutex<Option<Arc<VideoFrame>>>,
    seq: AtomicU64,
    /// Quando alguém leu pela última vez querendo RGBA (`now_ms`, 0 = nunca).
    rgba_wanted: AtomicU64,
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

    /// Quadro mais recente, se houver (quem lê quer RGBA).
    pub fn latest(&self) -> Option<Arc<VideoFrame>> {
        self.want_rgba();
        self.frame.lock().clone()
    }

    /// Quadro mais recente sem anotar que querem RGBA: a placa de vídeo, que
    /// converte o YUV de origem sozinha.
    pub fn peek(&self) -> Option<Arc<VideoFrame>> {
        self.frame.lock().clone()
    }

    /// Quadro mais recente junto com o número de sequência (quem lê quer RGBA).
    pub fn latest_with_seq(&self) -> Option<(u64, Arc<VideoFrame>)> {
        self.want_rgba();
        let guard = self.frame.lock();
        guard
            .as_ref()
            .map(|f| (self.seq.load(Ordering::Acquire), Arc::clone(f)))
    }

    /// Número de quadros publicados até agora.
    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Anota que alguém no processador quer o RGBA agora.
    pub fn want_rgba(&self) {
        self.rgba_wanted.store(now_ms(), Ordering::Relaxed);
    }

    /// Alguém quis o RGBA nos últimos `period`.
    pub fn rgba_wanted_within(&self, period: Duration) -> bool {
        let at = self.rgba_wanted.load(Ordering::Relaxed);
        at != 0
            && now_ms().saturating_sub(at) <= u64::try_from(period.as_millis()).unwrap_or(u64::MAX)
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
    fn yuv_frame_turns_into_rgba_only_when_read() {
        use crate::source_yuv::{Fit, SourceLayout, SourcePlane, SourceYuv, YuvRange};
        // NV12 2×2 todo branco (Y 235, U/V 128) num quadro 4×2: tarjas não,
        // mesma proporção? 2×2 em 4×2 = tarjas dos lados.
        let bytes: SharedBytes = Arc::new(vec![235, 235, 235, 235, 128, 128]);
        let yuv = SourceYuv::new(
            SourceLayout::Nv12,
            (2, 2),
            crate::YuvMatrix::Bt709,
            YuvRange::Limited,
            vec![
                SourcePlane {
                    offset: 0,
                    stride: 2,
                },
                SourcePlane {
                    offset: 4,
                    stride: 2,
                },
            ],
            bytes,
            (4, 2),
            Fit::inside(2, 2, (1, 1), (4, 2)),
        )
        .expect("quadro");
        let f = VideoFrame::from_yuv(yuv);
        assert_eq!((f.width(), f.height()), (4, 2));
        assert!(f.yuv().is_some());
        assert!(!f.converted_on_cpu());
        assert_eq!(f.pixel(0, 0), Some([0, 0, 0, 255]), "tarja");
        assert!(f.converted_on_cpu());
        assert_eq!(f.pixel(1, 1), Some([255, 255, 255, 255]));
        assert_eq!(f.data().len(), 4 * 2 * 4);
    }

    #[test]
    fn reading_for_rgba_is_noted_peek_is_not() {
        let slot = FrameSlot::new();
        assert!(!slot.rgba_wanted_within(Duration::from_secs(1)));
        slot.publish(Arc::new(VideoFrame::black(2, 2)));
        assert!(slot.peek().is_some());
        assert!(
            !slot.rgba_wanted_within(Duration::from_secs(1)),
            "a placa não conta"
        );
        assert!(slot.latest().is_some());
        assert!(slot.rgba_wanted_within(Duration::from_secs(1)));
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
