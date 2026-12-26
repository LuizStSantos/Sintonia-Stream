//! # sintonia-mixer
//!
//! Mixer de vídeo e áudio em tempo real, no modelo Preview/Program do vMix.
//!
//! - Roda em uma thread própria, no ritmo exato do [`VideoFormat`] do projeto.
//! - Lê o quadro mais recente de cada entrada ([`SourceHandle`]), compõe o
//!   Preview e o Program (com transições, T-bar e Fade To Black) e mistura
//!   o áudio (com "áudio segue o vídeo").
//! - Entrega cada quadro do Program, com o áudio correspondente, para as
//!   saídas registradas ([`ProgramSink`]): stream, gravação, etc.
//!
//! Esta crate não depende de GStreamer: as entradas e saídas concretas são
//! conectadas pela `sintonia-engine`.
//!
//! [`VideoFormat`]: sintonia_core::VideoFormat

pub mod compose;
pub mod compositor;
pub mod look;
mod loudness;
mod mixer;
mod sink;
mod source;
pub mod vertical;

pub use compositor::{
    BaseJob, Compositor, CompositorInfo, CpuCompositor, FrameJob, FrameOutput, LayerJob,
};
pub use mixer::{ALL_OVERLAYS, Mixer, MixerError, MixerEvent};
pub use sink::{ProgramSink, ProgramTick, SinkId};
pub use source::SourceHandle;
pub use vertical::{VerticalFrame, VerticalJob};
