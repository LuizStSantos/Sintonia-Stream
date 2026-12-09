//! # sintonia-output
//!
//! Saídas do Program baseadas em GStreamer: **Stream** (RTMP/RTMPS e SRT),
//! **Gravação** (MP4, MKV, MOV) e **Externa** sem compressão (NDI na rede e
//! SDI/HDMI por placa Blackmagic DeckLink).
//!
//! ```text
//! mixer ──ProgramTick──▶ OutputFeeder ──▶ appsrc(vídeo) ─ videoconvert ─ encoder H.264 ─ h264parse ─┐
//!                                     └─▶ appsrc(áudio) ─ audioconvert ─ encoder AAC ─── aacparse ──┴─ mux ─ sink
//! ```
//!
//! Cada destino roda em um pipeline independente: se um servidor RTMP cair,
//! a gravação e os demais destinos continuam.

mod decklink;
mod encoder;
mod error;
mod monitor;
mod pipeline;

pub use decklink::{decklink_outputs, probe_decklink_outputs};
pub use encoder::{
    AudioEncoderSpec, VideoEncoderSpec, available_audio_encoders, available_video_encoders,
    select_audio_encoder, select_video_encoder,
};
pub use error::{OutputError, OutputResult};
pub use monitor::{AudioMonitor, MonitorFeeder, audio_output_devices, probe_audio_outputs};
pub use pipeline::{OutputConfig, OutputFeeder, OutputPipeline, OutputTarget};
