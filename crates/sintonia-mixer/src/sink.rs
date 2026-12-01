//! Contrato das saídas que recebem o Program.

use std::sync::Arc;
use std::time::Duration;

use sintonia_core::VideoFrame;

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
    /// Quadro RGBA do Program.
    pub video: Arc<VideoFrame>,
    /// Áudio f32 estéreo intercalado correspondente a este quadro.
    pub audio: Arc<[f32]>,
}

/// Uma saída do Program (stream, gravação, saída externa...).
///
/// `push` é chamado na thread do mixer e **não pode bloquear**: implementações
/// devem apenas enfileirar o quadro (ex.: `appsrc` do GStreamer).
pub trait ProgramSink: Send + Sync {
    fn push(&self, tick: &ProgramTick);
}
