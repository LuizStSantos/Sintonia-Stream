//! Tipos de transição entre Preview e Program.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Efeito de transição.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TransitionKind {
    /// Troca instantânea.
    Cut,
    /// Dissolve cruzado.
    #[default]
    Fade,
    /// Cortina da esquerda para a direita.
    Wipe,
    /// A nova imagem empurra a anterior para a esquerda.
    Slide,
    /// A nova imagem cresce a partir do centro.
    Zoom,
}

impl TransitionKind {
    /// Todas as transições, na ordem exibida na interface.
    pub const ALL: [Self; 5] = [Self::Cut, Self::Fade, Self::Wipe, Self::Slide, Self::Zoom];

    /// Nome exibido na interface.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Fade => "Fade",
            Self::Wipe => "Wipe",
            Self::Slide => "Slide",
            Self::Zoom => "Zoom",
        }
    }
}

impl fmt::Display for TransitionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Transição configurada (efeito + duração), como os botões 1-4 do vMix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionConfig {
    pub kind: TransitionKind,
    pub duration_ms: u32,
}

impl TransitionConfig {
    pub const fn new(kind: TransitionKind, duration_ms: u32) -> Self {
        Self { kind, duration_ms }
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(u64::from(self.duration_ms))
    }
}

impl Default for TransitionConfig {
    fn default() -> Self {
        Self::new(TransitionKind::Fade, 500)
    }
}
