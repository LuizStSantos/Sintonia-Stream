//! Erros da engine.

use sintonia_core::{CoreError, InputId};
use sintonia_media::MediaError;
use sintonia_mixer::MixerError;
use sintonia_output::OutputError;

pub type EngineResult<T> = Result<T, EngineError>;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Media(#[from] MediaError),

    #[error(transparent)]
    Output(#[from] OutputError),

    #[error(transparent)]
    Mixer(#[from] MixerError),

    #[error(transparent)]
    Core(#[from] CoreError),

    #[error("entrada {0} não encontrada")]
    InputNotFound(InputId),

    #[error(
        "nenhum destino de transmissão habilitado e configurado (veja Configurações de Stream)"
    )]
    NoStreamDestination,

    #[error("falha ao criar a pasta de gravação {path}: {source}")]
    RecordingDir {
        path: std::path::PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("dispositivo não encontrado (foi desconectado?): {0}")]
    DeviceNotFound(String),

    #[error("{0}")]
    InvalidCapture(String),

    #[error("modelo de título {0} não encontrado (foi apagado no Composer?)")]
    ModelNotFound(u32),

    #[error("não foi possível criar o título: {0}")]
    Title(#[source] std::io::Error),

    #[error("{0}")]
    Multiple(String),

    #[error(
        "a camada de overlay {0} está travada: só a automação mexe nela \
         (destrave em Configurações → Camadas de overlay)"
    )]
    LayerLocked(usize),

    #[error(
        "\"{title}\" está na camada de overlay {layer}, que está travada: só a automação \
         mexe nela (destrave em Configurações → Camadas de overlay)"
    )]
    InputInLockedLayer { title: String, layer: usize },
}
