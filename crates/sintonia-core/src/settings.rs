//! Configurações persistentes do aplicativo (arquivo `settings.toml`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::format::VideoFormat;
use crate::transition::{TransitionConfig, TransitionKind};

/// Quantidade de destinos de transmissão simultâneos (como no vMix).
pub const STREAM_DESTINATIONS: usize = 3;

/// Raiz das configurações.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Formato de vídeo do projeto (alterar exige reiniciar).
    pub video: VideoFormat,
    /// Transição do botão "Quick Play".
    pub quick_play: TransitionConfig,
    /// Os quatro botões de transição configuráveis.
    pub transitions: [TransitionConfig; 4],
    /// Duração do Fade To Black (FTB).
    pub ftb_duration_ms: u32,
    pub stream: StreamSettings,
    pub recording: RecordingSettings,
    pub interface: InterfaceSettings,
}

/// Preferências da interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceSettings {
    /// Tema claro do Sintonia (o padrão é o escuro).
    pub light_theme: bool,
    /// Mostrar o mixer de áudio ao lado das entradas.
    pub show_audio_mixer: bool,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            light_theme: false,
            show_audio_mixer: true,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            video: VideoFormat::default(),
            quick_play: TransitionConfig::new(TransitionKind::Fade, 500),
            transitions: [
                TransitionConfig::new(TransitionKind::Fade, 500),
                TransitionConfig::new(TransitionKind::Wipe, 600),
                TransitionConfig::new(TransitionKind::Slide, 600),
                TransitionConfig::new(TransitionKind::Zoom, 600),
            ],
            ftb_duration_ms: 1000,
            stream: StreamSettings::default(),
            recording: RecordingSettings::default(),
            interface: InterfaceSettings::default(),
        }
    }
}

impl Settings {
    /// Caminho padrão do arquivo de configurações do usuário, por SO:
    /// - Linux: `~/.config/sintonia-stream/settings.toml`
    /// - macOS: `~/Library/Application Support/br.Sintonia.Sintonia-Stream/settings.toml`
    /// - Windows: `%APPDATA%\Sintonia\Sintonia Stream\config\settings.toml`
    pub fn default_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("br", "Sintonia", "Sintonia Stream")
            .map(|dirs| dirs.config_dir().join("settings.toml"))
    }

    /// Carrega do disco. Se o arquivo não existir, devolve o padrão.
    pub fn load(path: &Path) -> CoreResult<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(CoreError::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        let settings: Self = toml::from_str(&text).map_err(|e| CoreError::InvalidSettings {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        settings
            .video
            .validate()
            .map_err(|e| CoreError::InvalidSettings {
                path: path.to_owned(),
                message: e.to_string(),
            })?;
        Ok(settings)
    }

    /// Carrega do disco; em caso de erro registra um aviso e usa o padrão.
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|e| {
            tracing::warn!("usando configurações padrão: {e}");
            Self::default()
        })
    }

    /// Salva de forma atômica (escreve em arquivo temporário e renomeia).
    pub fn save(&self, path: &Path) -> CoreResult<()> {
        let io_err = |source| CoreError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| CoreError::InvalidSettings {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(io_err)?;
        fs::rename(&tmp, path).map_err(io_err)?;
        Ok(())
    }
}

/// Configurações de transmissão.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamSettings {
    pub destinations: Vec<StreamDestination>,
}

impl Default for StreamSettings {
    fn default() -> Self {
        Self {
            destinations: (0..STREAM_DESTINATIONS)
                .map(|i| StreamDestination {
                    enabled: i == 0,
                    ..StreamDestination::default()
                })
                .collect(),
        }
    }
}

/// Serviço de streaming (preenche a URL automaticamente).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StreamService {
    #[default]
    Custom,
    YouTube,
    Twitch,
    Facebook,
}

impl StreamService {
    pub const ALL: [Self; 4] = [Self::Custom, Self::YouTube, Self::Twitch, Self::Facebook];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Custom => "Personalizado (RTMP/SRT)",
            Self::YouTube => "YouTube",
            Self::Twitch => "Twitch",
            Self::Facebook => "Facebook",
        }
    }

    /// URL de ingestão padrão do serviço.
    pub const fn default_url(self) -> Option<&'static str> {
        match self {
            Self::Custom => None,
            Self::YouTube => Some("rtmp://a.rtmp.youtube.com/live2"),
            Self::Twitch => Some("rtmp://live.twitch.tv/app"),
            Self::Facebook => Some("rtmps://live-api-s.facebook.com:443/rtmp"),
        }
    }
}

/// Protocolo de transporte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum StreamProtocol {
    /// RTMP / RTMPS (FLV).
    #[default]
    Rtmp,
    /// SRT (MPEG-TS).
    Srt,
}

impl StreamProtocol {
    pub const ALL: [Self; 2] = [Self::Rtmp, Self::Srt];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rtmp => "RTMP",
            Self::Srt => "SRT",
        }
    }
}

/// Um destino de transmissão.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamDestination {
    pub enabled: bool,
    pub service: StreamService,
    pub protocol: StreamProtocol,
    /// URL do servidor (sem a chave).
    pub url: String,
    /// Chave de transmissão (nunca é exibida em logs).
    pub stream_key: String,
    pub encoder: EncoderSettings,
}

impl Default for StreamDestination {
    fn default() -> Self {
        Self {
            enabled: false,
            service: StreamService::Custom,
            protocol: StreamProtocol::Rtmp,
            url: String::new(),
            stream_key: String::new(),
            encoder: EncoderSettings::default(),
        }
    }
}

impl fmt::Debug for StreamDestination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamDestination")
            .field("enabled", &self.enabled)
            .field("service", &self.service)
            .field("protocol", &self.protocol)
            .field("url", &self.url)
            .field("stream_key", &"<oculta>")
            .field("encoder", &self.encoder)
            .finish()
    }
}

impl StreamDestination {
    /// URL final usada pelo GStreamer (inclui a chave).
    ///
    /// - RTMP: `{url}/{chave}`
    /// - SRT: `{url}` com `streamid={chave}` quando a chave é informada.
    pub fn full_url(&self) -> String {
        let url = self.url.trim();
        let key = self.stream_key.trim();
        if key.is_empty() {
            return url.to_owned();
        }
        match self.protocol {
            StreamProtocol::Rtmp => format!("{}/{}", url.trim_end_matches('/'), key),
            StreamProtocol::Srt => {
                if url.contains("streamid=") {
                    url.to_owned()
                } else if url.contains('?') {
                    format!("{url}&streamid={key}")
                } else {
                    format!("{url}?streamid={key}")
                }
            }
        }
    }

    /// URL segura para exibir/registrar (sem a chave).
    pub fn display_url(&self) -> String {
        if self.url.trim().is_empty() {
            "(sem URL)".to_owned()
        } else {
            self.url.trim().to_owned()
        }
    }

    /// Verdadeiro se há informação suficiente para transmitir.
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty()
    }
}

/// Velocidade do encoder de software (x264). Mais rápido = menos CPU, menos qualidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum EncoderPreset {
    Ultrafast,
    Superfast,
    #[default]
    Veryfast,
    Faster,
    Fast,
    Medium,
}

impl EncoderPreset {
    pub const ALL: [Self; 6] = [
        Self::Ultrafast,
        Self::Superfast,
        Self::Veryfast,
        Self::Faster,
        Self::Fast,
        Self::Medium,
    ];

    /// Nome usado pela propriedade `speed-preset` do x264.
    pub const fn x264_name(self) -> &'static str {
        match self {
            Self::Ultrafast => "ultrafast",
            Self::Superfast => "superfast",
            Self::Veryfast => "veryfast",
            Self::Faster => "faster",
            Self::Fast => "fast",
            Self::Medium => "medium",
        }
    }
}

/// Qualidade de codificação (H.264 + AAC).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncoderSettings {
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub keyframe_interval_s: u32,
    pub preset: EncoderPreset,
    /// Tenta usar encoder de hardware (NVENC, QuickSync, VideoToolbox, Media Foundation, VA).
    pub hardware: bool,
}

impl Default for EncoderSettings {
    fn default() -> Self {
        Self {
            video_bitrate_kbps: 4500,
            audio_bitrate_kbps: 160,
            keyframe_interval_s: 2,
            preset: EncoderPreset::Veryfast,
            hardware: false,
        }
    }
}

/// Contêiner de gravação.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RecordingContainer {
    #[default]
    Mp4,
    Mkv,
    Mov,
}

impl RecordingContainer {
    pub const ALL: [Self; 3] = [Self::Mp4, Self::Mkv, Self::Mov];

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mov => "mov",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4 (H.264/AAC)",
            Self::Mkv => "MKV (H.264/AAC) - resistente a falhas",
            Self::Mov => "MOV (H.264/AAC)",
        }
    }
}

/// Configurações de gravação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecordingSettings {
    pub directory: PathBuf,
    pub container: RecordingContainer,
    pub encoder: EncoderSettings,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        let directory = directories::UserDirs::new()
            .and_then(|u| u.video_dir().map(Path::to_path_buf))
            .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Sintonia Stream");
        Self {
            directory,
            container: RecordingContainer::Mp4,
            encoder: EncoderSettings {
                video_bitrate_kbps: 12_000,
                audio_bitrate_kbps: 192,
                keyframe_interval_s: 2,
                preset: EncoderPreset::Veryfast,
                hardware: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_toml() {
        let dir = std::env::temp_dir().join(format!("sintonia-settings-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let mut s = Settings::default();
        s.stream.destinations[0].url = "rtmp://localhost/live".into();
        s.stream.destinations[0].stream_key = "segredo".into();
        s.save(&path).expect("salvar");
        let loaded = Settings::load(&path).expect("carregar");
        assert_eq!(s, loaded);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_file_gives_default() {
        let s = Settings::load(Path::new("/caminho/que/nao/existe/settings.toml")).expect("padrão");
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn partial_file_is_accepted() {
        let s: Settings = toml::from_str("ftb_duration_ms = 2000\n").expect("parcial");
        assert_eq!(s.ftb_duration_ms, 2000);
        assert_eq!(s.stream.destinations.len(), STREAM_DESTINATIONS);
    }

    #[test]
    fn full_url_rtmp_and_srt() {
        let mut d = StreamDestination {
            url: "rtmp://a.rtmp.youtube.com/live2/".into(),
            stream_key: "abcd".into(),
            ..Default::default()
        };
        assert_eq!(d.full_url(), "rtmp://a.rtmp.youtube.com/live2/abcd");
        d.protocol = StreamProtocol::Srt;
        d.url = "srt://host:9000?latency=200".into();
        assert_eq!(d.full_url(), "srt://host:9000?latency=200&streamid=abcd");
        d.stream_key.clear();
        assert_eq!(d.full_url(), "srt://host:9000?latency=200");
    }

    #[test]
    fn debug_hides_stream_key() {
        let d = StreamDestination {
            stream_key: "super-secreta".into(),
            ..Default::default()
        };
        assert!(!format!("{d:?}").contains("super-secreta"));
    }
}
