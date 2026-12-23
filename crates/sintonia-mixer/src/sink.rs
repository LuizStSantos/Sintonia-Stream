//! Contrato das saídas que recebem o Program.

use std::sync::Arc;
use std::time::Duration;

use sintonia_core::{VideoFrame, YuvFormat, YuvFrame};

/// Identificador de uma saída registrada no mixer.
pub type SinkId = u64;

/// Um "tique" do Program: um quadro de vídeo e o áudio que dura o mesmo tempo.
#[derive(Debug, Clone)]
pub struct ProgramTick {
    /// Índice do quadro desde que o mixer iniciou.
    pub index: u64,
    /// Instante de apresentação (relativo ao início do mixer).
    pub pts: Duration,
    /// Duração do quadro.
    pub duration: Duration,
    /// Quadro RGBA do Program (com as camadas desta saída).
    pub video: Arc<VideoFrame>,
    /// A mesma imagem no formato que a saída pediu
    /// ([`ProgramSink::wants_yuv`]), quando a placa de vídeo converteu. `None`
    /// = use `video` (mixer no processador, ou quadro que a placa não
    /// converteu).
    pub yuv: Option<Arc<YuvFrame>>,
    /// Áudio f32 estéreo intercalado correspondente a este quadro.
    pub audio: Arc<[f32]>,
}

/// Uma saída do Program (stream, gravação, saída externa...).
///
/// `push` é chamado na thread do mixer e **não pode bloquear**: implementações
/// devem apenas enfileirar o quadro (ex.: `appsrc` do GStreamer).
pub trait ProgramSink: Send + Sync {
    fn push(&self, tick: &ProgramTick);

    /// O formato que a saída prefere (NV12 nos encoders, UYVY ou v210 no NDI
    /// e no SDI): com o mixer na placa de vídeo, a placa converte e a saída
    /// não gasta processador com isso. `None` = só RGBA.
    fn wants_yuv(&self) -> Option<YuvFormat> {
        None
    }

    /// A saída usa o vídeo (`false` = só o som, como o "Ouvir no
    /// computador"): sem nenhuma que use o RGBA, o mixer na placa não precisa
    /// trazer o Program de volta para a memória.
    fn wants_video(&self) -> bool {
        true
    }
}
