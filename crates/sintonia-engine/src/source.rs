//! Entradas de arquivo e ao vivo atrás de uma interface única.

use std::sync::Arc;
use std::time::Duration;

use sintonia_core::look::InputLook;
use sintonia_core::state::{InputInfo, InputKind};
use sintonia_core::{InputId, VideoFrame};
use sintonia_media::{CaptureInput, FileInput};
use sintonia_mixer::SourceHandle;

use crate::overlays::TitleEntry;

/// Uma entrada da produção: arquivo (vídeo, imagem, áudio) ou fonte ao vivo
/// (câmera, Blackmagic, NDI, microfone, gerador). Fontes ao vivo estão sempre
/// rodando: play, pause, seek e loop não se aplicam a elas. Títulos (modelos do
/// Composer) também: o "play" deles é a animação de entrada.
pub(crate) enum Source {
    File(FileInput),
    Live(CaptureInput),
    Title(Box<TitleEntry>),
}

impl Source {
    pub fn id(&self) -> InputId {
        match self {
            Self::File(f) => f.id(),
            Self::Live(l) => l.id(),
            Self::Title(t) => t.id(),
        }
    }

    pub fn set_title(&mut self, title: &str) {
        match self {
            Self::File(f) => f.set_title(title),
            Self::Live(l) => l.set_title(title),
            Self::Title(t) => t.set_title(title),
        }
    }

    /// Vídeo que chega de câmera, placa, rede ou arquivo de vídeo — o que
    /// pode subir para a placa no YUV de origem (imagem e título não).
    pub fn moving_video(&self) -> bool {
        match self {
            Self::File(f) => f.kind() == InputKind::Video && f.has_video(),
            Self::Live(l) => l.has_video(),
            Self::Title(_) => false,
        }
    }

    pub fn source_handle(&self) -> SourceHandle {
        match self {
            Self::File(f) => f.source_handle(),
            Self::Live(l) => l.source_handle(),
            Self::Title(t) => t.source_handle(),
        }
    }

    pub fn thumbnail(&self) -> Option<(u64, Arc<VideoFrame>)> {
        match self {
            Self::File(f) => f.thumbnail(),
            Self::Live(l) => l.thumbnail(),
            Self::Title(t) => t.thumbnail(),
        }
    }

    /// Ajustes de imagem (títulos não têm: ficam sempre neutros).
    pub fn look(&self) -> InputLook {
        match self {
            Self::File(f) => f.look(),
            Self::Live(l) => l.look(),
            Self::Title(_) => InputLook::default(),
        }
    }

    /// `false` para títulos (o Composer já cuida da posição e das cores).
    pub fn set_look(&self, look: InputLook) -> bool {
        match self {
            Self::File(f) => f.set_look(look),
            Self::Live(l) => l.set_look(look),
            Self::Title(_) => return false,
        }
        true
    }

    pub fn raw_frame(&self) -> Option<Arc<VideoFrame>> {
        match self {
            Self::File(f) => f.raw_frame(),
            Self::Live(l) => l.raw_frame(),
            Self::Title(t) => t.source_handle().video.latest(),
        }
    }

    pub fn info(&self, number: usize) -> InputInfo {
        match self {
            Self::File(f) => f.info(number),
            Self::Live(l) => l.info(number),
            Self::Title(t) => t.info(number),
        }
    }

    pub fn play(&self) {
        match self {
            Self::File(f) => f.play(),
            Self::Title(t) => t.input().play_in(),
            Self::Live(_) => {}
        }
    }

    pub fn as_title(&self) -> Option<&TitleEntry> {
        match self {
            Self::Title(t) => Some(t),
            _ => None,
        }
    }

    pub fn as_title_mut(&mut self) -> Option<&mut TitleEntry> {
        match self {
            Self::Title(t) => Some(t),
            _ => None,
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

    pub fn set_marks(&self, mark_in: Option<Duration>, mark_out: Option<Duration>) {
        if let Self::File(f) = self {
            f.set_marks(mark_in, mark_out);
        }
    }
}
