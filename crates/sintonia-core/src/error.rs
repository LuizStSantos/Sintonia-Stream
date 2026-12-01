//! Erros do domínio.

use std::path::PathBuf;

/// Resultado padrão da crate.
pub type CoreResult<T> = Result<T, CoreError>;

/// Erros que podem ocorrer nas operações da crate `sintonia-core`.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("falha de E/S em {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("arquivo de configuração inválido ({path}): {message}")]
    InvalidSettings { path: PathBuf, message: String },

    #[error("quadro de vídeo inválido: esperado {expected} bytes, recebido {actual}")]
    InvalidFrameSize { expected: usize, actual: usize },

    #[error("formato de vídeo inválido: {0}")]
    InvalidVideoFormat(String),
}
