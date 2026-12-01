//! Entradas de arquivo e ao vivo atrás de uma interface única.

use std::sync::Arc;
use std::time::Duration;

use sintonia_core::state::InputInfo;
use sintonia_core::{InputId, VideoFrame};
use sintonia_media::{CaptureInput, FileInput};
use sintonia_mixer::SourceHandle;

/// Uma entrada da produção: arquivo (vídeo, imagem, áudio) ou fonte ao vivo
/// (câmera, Blackmagic, NDI, microfone, gerador). Fontes ao vivo estão sempre
/// rodando: play, pause, seek e loop não se aplicam a elas.
pub(crate) enum Source {
    File(FileInput),
    Live(CaptureInput),
}

impl Source {
    pub fn id(&self) -> InputId {
        match self {
            Self::File(f) => f.id(),
            Self::Live(l) => l.id(),
        }
    }

    pub fn set_title(&mut self, title: &str) {
        match self {
            Self::File(f) => f.set_title(title),
            Self::Live(l) => l.set_title(title),
        }
    }

    pub fn source_handle(&self) -> SourceHandle {
        match self {
            Self::File(f) => f.source_handle(),
            Self::Live(l) => l.source_handle(),
        }
    }

    pub fn thumbnail(&self) -> Option<(u64, Arc<VideoFrame>)> {
        match self {
            Self::File(f) => f.thumbnail(),
            Self::Live(l) => l.thumbnail(),
        }
    }

    pub fn info(&self, number: usize) -> InputInfo {
        match self {
            Self::File(f) => f.info(number),
            Self::Live(l) => l.info(number),
        }
    }

    pub fn play(&self) {
        if let Self::File(f) = self {
            f.play();
        }
    }

    pub fn pause(&self) {
        if let Self::File(f) = self {
            f.pause();
        }
    }

    pub fn toggle_play(&self) {
        if let Self::File(f) = self {
            f.toggle_play();
        }
    }

    pub fn restart(&self) {
        if let Self::File(f) = self {
            f.restart();
        }
    }

    pub fn seek(&self, position: Duration) {
        if let Self::File(f) = self {
            f.seek(position);
        }
    }

    pub fn set_looping(&self, looping: bool) {
        if let Self::File(f) = self {
            f.set_looping(looping);
        }
    }
}
