//! # sintonia-engine
//!
//! Fachada única usada pela interface. Orquestra:
//!
//! - **entradas** (`sintonia-media`): arquivos (play/pause/seek/loop) e fontes ao vivo
//!   (câmeras USB/virtuais, Blackmagic, NDI, microfones, gerador), áudio de uma
//!   entrada usado por outra (câmera + microfone);
//! - **mixer** (`sintonia-mixer`): Preview/Program, transições, T-bar, FTB;
//! - **saídas** (`sintonia-output`): até 3 destinos de Stream e a Gravação;
//! - **automação**: auto play ao entrar no Program e auto pause ao sair (como no vMix).
//!
//! Todas as operações são thread-safe (`&self`) e rápidas; operações lentas
//! (finalizar uma gravação, por exemplo) acontecem em segundo plano.

mod engine;
mod error;
mod source;

pub use engine::{Diagnostics, Engine, EngineSnapshot, MonitorInfo, free_space};
pub use error::{EngineError, EngineResult};

// Reexporta os tipos de domínio para que a UI dependa só da engine + core.
pub use sintonia_core as core;
