//! Dispositivos de captura e pedidos de entrada ao vivo.
//!
//! Descrição neutra (sem GStreamer): a interface lista [`CaptureDevice`]s e
//! monta um [`CaptureRequest`]; a engine traduz para os elementos de cada SO.

use crate::ids::InputId;
use crate::state::InputKind;

/// Grupo de dispositivos, como nas abas da janela "Adicionar Entrada".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceCategory {
    /// Câmeras USB, câmeras virtuais e placas de captura genéricas.
    Camera,
    /// Placas Blackmagic (DeckLink, UltraStudio, Intensity).
    Blackmagic,
    /// Fontes NDI encontradas na rede.
    Ndi,
    /// Microfones e linhas: P2, USB, placa de som, ASIO.
    Audio,
}

impl DeviceCategory {
    pub const ALL: [Self; 4] = [Self::Camera, Self::Blackmagic, Self::Ndi, Self::Audio];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Camera => "Câmera",
            Self::Blackmagic => "Blackmagic",
            Self::Ndi => "NDI",
            Self::Audio => "Áudio",
        }
    }

    /// Tipo de entrada criado a partir de um dispositivo desta categoria.
    pub const fn input_kind(self) -> InputKind {
        match self {
            Self::Camera => InputKind::Camera,
            Self::Blackmagic => InputKind::Blackmagic,
            Self::Ndi => InputKind::Ndi,
            Self::Audio => InputKind::AudioDevice,
        }
    }

    /// A fonte de vídeo traz áudio junto (SDI/HDMI embutido, NDI).
    pub const fn has_embedded_audio(self) -> bool {
        matches!(self, Self::Blackmagic | Self::Ndi)
    }
}

/// Um dispositivo encontrado no sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureDevice {
    /// Identificador estável na sessão (use para pedir a entrada).
    pub key: String,
    /// Nome mostrado ao operador ("Logitech C920", "DeckLink Mini Recorder 4K").
    pub name: String,
    pub category: DeviceCategory,
    /// API do sistema ("Media Foundation", "V4L2", "WASAPI", "ASIO"...).
    pub api: String,
}

impl CaptureDevice {
    /// "Nome (API)".
    pub fn describe(&self) -> String {
        if self.api.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.api)
        }
    }
}

/// De onde vem o vídeo de uma entrada ao vivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoChoice {
    /// Dispositivo pela [`CaptureDevice::key`].
    Device(String),
    /// Barras de cor (gerador de teste).
    ColorBars,
}

/// De onde vem o áudio de uma entrada ao vivo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AudioChoice {
    /// Sem áudio.
    #[default]
    None,
    /// Áudio que vem junto com o vídeo (SDI/HDMI da Blackmagic, NDI).
    Embedded,
    /// Outro dispositivo de áudio (microfone P2/USB, placa de som) no mesmo
    /// pipeline do vídeo, pela [`CaptureDevice::key`].
    Device(String),
    /// Tom de teste de 1 kHz.
    Tone,
    /// Áudio de uma entrada que já existe (ex.: um microfone já adicionado).
    Input(InputId),
}

/// Pedido de nova entrada ao vivo.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CaptureRequest {
    /// `None` = entrada só de áudio.
    pub video: Option<VideoChoice>,
    pub audio: AudioChoice,
    /// Título da entrada; vazio usa o nome do dispositivo.
    pub title: Option<String>,
}

impl CaptureRequest {
    /// Pedido válido: precisa de vídeo ou de algum áudio próprio.
    pub fn is_valid(&self) -> bool {
        match (&self.video, &self.audio) {
            (None, AudioChoice::None | AudioChoice::Embedded | AudioChoice::Input(_)) => false,
            (None, _) | (Some(_), _) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_validation() {
        let mut r = CaptureRequest::default();
        assert!(!r.is_valid(), "sem vídeo nem áudio");
        r.audio = AudioChoice::Device("mic".into());
        assert!(r.is_valid(), "só áudio de dispositivo");
        r.audio = AudioChoice::Embedded;
        assert!(!r.is_valid(), "áudio embutido precisa de vídeo");
        r.video = Some(VideoChoice::ColorBars);
        assert!(r.is_valid());
    }

    #[test]
    fn categories_map_to_kinds() {
        assert_eq!(
            DeviceCategory::Blackmagic.input_kind(),
            InputKind::Blackmagic
        );
        assert!(DeviceCategory::Ndi.has_embedded_audio());
        assert!(!DeviceCategory::Camera.has_embedded_audio());
        assert!(InputKind::Camera.is_live());
        assert!(!InputKind::Camera.has_timeline());
        assert!(InputKind::Video.has_timeline());
    }
}
