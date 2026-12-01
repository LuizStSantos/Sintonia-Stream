//! Erros das entradas de mídia.

use std::path::PathBuf;

pub type MediaResult<T> = Result<T, MediaError>;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("falha ao inicializar o GStreamer: {0}")]
    Init(String),

    #[error("arquivo não encontrado: {0}")]
    FileNotFound(PathBuf),

    #[error("elemento GStreamer ausente: '{0}' (instale os plugins do GStreamer)")]
    MissingElement(String),

    #[error("erro do GStreamer: {0}")]
    Gst(String),
}

impl From<gst::glib::BoolError> for MediaError {
    fn from(e: gst::glib::BoolError) -> Self {
        Self::Gst(e.to_string())
    }
}

impl From<gst::StateChangeError> for MediaError {
    fn from(e: gst::StateChangeError) -> Self {
        Self::Gst(format!("falha na mudança de estado: {e}"))
    }
}
