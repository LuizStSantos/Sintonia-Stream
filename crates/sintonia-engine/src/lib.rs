//! # sintonia-engine
//!
//! Fachada única usada pela interface. Orquestra:
//!
//! - **entradas** (`sintonia-media`): arquivos (play/pause/seek/loop) e fontes ao vivo
//!   (câmeras USB/virtuais, Blackmagic, NDI, microfones, gerador), áudio de uma
//!   entrada usado por outra (câmera + microfone);
//! - **mixer** (`sintonia-mixer`): Preview/Program, transições, T-bar, FTB;
//! - **saídas** (`sintonia-output`): até 5 destinos de Stream e a Gravação;
//! - **overlays e títulos** (`sintonia-overlay`): qualquer entrada nas 4 camadas de
//!   overlay (efeito e tempo no ar por camada); títulos feitos com os modelos do
//!   Composer são entradas, com texto editável e fontes de dados;
//! - **presets**: a produção inteira (entradas, propriedades, Preview/Output,
//!   PlayList) salva num arquivo e aberta de novo em segundo plano;
//! - **automação**: auto play ao entrar no Program e auto pause ao sair (como no vMix)
//!   e regras "quando X, faça Y" (horário com fuso, entrada no Output, vídeo que
//!   terminou, transmissão/gravação → transmitir, gravar, cortar, overlays...).
//!
//! Todas as operações são thread-safe (`&self`) e rápidas; operações lentas
//! (finalizar uma gravação, por exemplo) acontecem em segundo plano.

mod engine;
mod error;
mod overlays;
mod playlist;
mod source;

pub use engine::{
    AutomationLogEntry, AutomationStatus, CameraFormatInfo, Diagnostics, Engine, EngineSnapshot,
    GpuStatus, MonitorInfo, PresetEvent, PresetProgress, ScreenRequest, VerticalStatus,
    browser_label, free_space,
};
pub use error::{EngineError, EngineResult};
pub use overlays::TitleFields;
pub use playlist::{Playlist, PlaylistItem, PlaylistOptions, PlaylistStatus};

// Reexporta os tipos de domínio para que a UI dependa só da engine + core.
pub use sintonia_core as core;
/// Placa de vídeo: placas, escolha e teste (os tipos; o trabalho é da engine).
pub use sintonia_gpu as gpu;
/// Exportar/importar modelos do Composer (E/S de disco: fora da thread da UI).
pub use sintonia_overlay::package as model_package;
