//! Erros das saídas.

pub type OutputResult<T> = Result<T, OutputError>;

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("elemento GStreamer ausente: '{0}' (instale os plugins do GStreamer)")]
    MissingElement(String),

    #[error("nenhum encoder H.264 disponível (instale gst-plugins-ugly/x264 ou openh264)")]
    NoVideoEncoder,

    #[error("nenhum encoder AAC disponível (instale gst-libav ou gst-plugins-bad)")]
    NoAudioEncoder,

    #[error("destino inválido: {0}")]
    InvalidTarget(String),

    #[error("erro do GStreamer: {0}")]
    Gst(String),
}

impl From<gst::glib::BoolError> for OutputError {
    fn from(e: gst::glib::BoolError) -> Self {
        Self::Gst(e.to_string())
    }
}

impl From<gst::StateChangeError> for OutputError {
    fn from(e: gst::StateChangeError) -> Self {
        Self::Gst(format!("falha ao iniciar o pipeline: {e}"))
    }
}
