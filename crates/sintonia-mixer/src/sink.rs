//! Contrato das saídas que recebem o Program.

use std::sync::Arc;
use std::time::Duration;

use sintonia_core::{Nv12Frame, VideoFrame};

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
    /// A mesma imagem em NV12, quando a saída pediu
    /// ([`ProgramSink::wants_nv12`]) e a placa de vídeo converteu. `None` =
    /// use `video` (mixer no processador, ou quadro que a placa não converteu).
    pub nv12: Option<Arc<Nv12Frame>>,
    /// Áudio f32 estéreo intercalado correspondente a este quadro.
    pub audio: Arc<[f32]>,
}

/// Uma saída do Program (stream, gravação, saída externa...).
///
/// `push` é chamado na thread do mixer e **não pode bloquear**: implementações
/// devem apenas enfileirar o quadro (ex.: `appsrc` do GStreamer).
pub trait ProgramSink: Send + Sync {
    fn push(&self, tick: &ProgramTick);

    /// A saída prefere o quadro em NV12 (encoders): com o mixer na placa de
    /// vídeo, a placa converte e a saída não gasta processador com isso.
    fn wants_nv12(&self) -> bool {
        false
    }
}
