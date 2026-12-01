//! Ponto de conexão entre uma entrada e o mixer.

use std::sync::Arc;

use sintonia_core::FrameSlot;
use sintonia_core::audio::{AudioControls, AudioRing, SharedAudioRing};

/// O que o mixer precisa de uma entrada: o quadro mais recente, o buffer de
/// áudio e os controles de áudio. A entrada (GStreamer) escreve; o mixer lê.
#[derive(Debug, Clone)]
pub struct SourceHandle {
    pub video: Arc<FrameSlot>,
    pub audio: SharedAudioRing,
    pub controls: Arc<AudioControls>,
}

impl SourceHandle {
    pub fn new() -> Self {
        Self {
            video: Arc::new(FrameSlot::new()),
            audio: AudioRing::shared(),
            controls: AudioControls::shared(),
        }
    }
}

impl Default for SourceHandle {
    fn default() -> Self {
        Self::new()
    }
}
