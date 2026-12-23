//! Ponto de conexão entre uma entrada e o mixer.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sintonia_core::FrameSlot;
use sintonia_core::audio::{AudioControls, AudioRing, SharedAudioRing};

use crate::look::LookControl;

/// O que o mixer precisa de uma entrada: o quadro mais recente, o buffer de
/// áudio e os controles de áudio. A entrada (GStreamer) escreve; o mixer lê.
#[derive(Debug, Clone)]
pub struct SourceHandle {
    pub video: Arc<FrameSlot>,
    pub audio: SharedAudioRing,
    pub controls: Arc<AudioControls>,
    /// Ajustes de imagem (cor, key, posição) aplicados pela própria entrada.
    pub look: Arc<LookControl>,
    /// O mixer está desenhando na placa de vídeo (o mixer avisa): a entrada
    /// pode mandar o YUV de origem, sem converter nem escalar (ADR 0006, fase 4).
    pub on_gpu: Arc<AtomicBool>,
}

impl SourceHandle {
    pub fn new() -> Self {
        Self {
            video: Arc::new(FrameSlot::new()),
            audio: AudioRing::shared(),
            controls: AudioControls::shared(),
            look: Arc::new(LookControl::new()),
            on_gpu: Arc::new(AtomicBool::new(false)),
        }
    }

    /// O mixer está na placa de vídeo.
    pub fn mixer_on_gpu(&self) -> bool {
        self.on_gpu.load(Ordering::Acquire)
    }

    /// O quadro mais recente é cru — no YUV de origem e/ou com os ajustes de
    /// imagem por aplicar: quem converte e ajusta é a placa.
    pub fn delivers_raw(&self) -> bool {
        self.video.peek().is_some_and(|f| f.is_raw())
    }

    /// O quadro mais recente é entrelaçado e inteiro (os dois campos): quem
    /// desentrelaça é a placa.
    pub fn delivers_fields(&self) -> bool {
        self.video
            .peek()
            .is_some_and(|f| f.unadjusted().yuv().is_some_and(|s| s.field().is_some()))
    }
}

impl Default for SourceHandle {
    fn default() -> Self {
        Self::new()
    }
}
