//! # sintonia-core
//!
//! Tipos de domínio compartilhados por todas as crates do Sintonia Stream.
//!
//! Esta crate **não depende de GStreamer nem de UI**: ela define o "idioma"
//! comum (identificadores, formatos, quadros de vídeo, buffers de áudio,
//! configurações e snapshots de estado) e pode ser testada em qualquer
//! plataforma sem bibliotecas nativas.

pub mod api;
pub mod audio;
pub mod automation;
pub mod camera;
pub mod capture;
pub mod category;
pub mod center_column;
pub mod error;
pub mod format;
pub mod frame;
pub mod gpu;
pub mod ids;
pub mod look;
pub mod loudness;
pub mod navegador;
pub mod ndi;
pub mod overlay;
pub mod preset;
pub mod redact;
pub mod safe_area;
pub mod sdi;
pub mod settings;
pub mod source_yuv;
pub mod state;
pub mod time;
pub mod transition;
pub mod vertical;
pub mod yuv;

pub use error::{CoreError, CoreResult};
pub use format::{AUDIO_FORMAT, AudioFormat, VideoFormat};
pub use frame::{FrameSlot, VideoFrame};
pub use ids::InputId;
pub use transition::{TransitionConfig, TransitionKind};
pub use yuv::{YuvFormat, YuvFrame, YuvLayout, YuvMatrix};

/// Nome do produto exibido na interface e nos metadados.
pub const PRODUCT_NAME: &str = "Sintonia Stream";

/// Versão do produto (vem do `[workspace.package]`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Autor do Sintonia Stream (vem do `[workspace.package]`).
pub const AUTHOR: &str = env!("CARGO_PKG_AUTHORS");

/// Página do projeto no GitHub (código, versões e downloads).
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
