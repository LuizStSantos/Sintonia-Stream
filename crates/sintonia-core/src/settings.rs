//! Configurações persistentes do aplicativo (arquivo `settings.toml`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::format::VideoFormat;
use crate::loudness::{LoudnessConfig, LoudnessMode, LoudnessStandard, LoudnessTarget};
use crate::overlay::OverlaySettings;
use crate::transition::{TransitionConfig, TransitionKind};

/// Quantidade de destinos de transmissão simultâneos (como no vMix).
pub const STREAM_DESTINATIONS: usize = 5;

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
    pub audio: AudioSettings,
    pub interface: InterfaceSettings,
    /// Modelos do Composer e fontes de dados dos overlays.
    pub overlays: OverlaySettings,
    /// MultiCorder: cada entrada gravada num arquivo separado.
    pub multicorder: MultiCorderSettings,
    /// Saída Externa: NDI na rede e SDI/HDMI por placa Blackmagic.
    pub external: ExternalSettings,
    /// Presets: o último aberto/salvo e os recentes.
    pub presets: PresetSettings,
    /// Automação: regras "quando X, faça Y".
    pub automation: crate::automation::AutomationSettings,
    /// Saída vertical 9:16 (redes sociais).
    pub vertical: crate::vertical::VerticalSettings,
    /// Nomes das categorias de entradas (cores).
    pub categories: crate::category::CategorySettings,
    /// API de controle remoto (HTTP, WebSocket, TCP no formato do vMix).
    pub api: crate::api::ApiSettings,
    /// Placa de vídeo usada pelo programa (ou só o processador).
    pub gpu: crate::gpu::GpuSettings,
}

/// Presets abertos/salvos recentemente.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetSettings {
    /// Preset em uso (o "Salvar preset" grava nele).
    pub current: Option<PathBuf>,
    /// Mais recentes primeiro.
    pub recent: Vec<PathBuf>,
    /// Abrir o último preset ao iniciar o programa.
    pub open_last_on_start: bool,
}

impl PresetSettings {
    /// Quantos presets a lista de recentes guarda.
    pub const RECENT_MAX: usize = 8;

    /// Marca `path` como o preset em uso e o põe no topo dos recentes.
    pub fn touch(&mut self, path: &Path) {
        self.current = Some(path.to_owned());
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(Self::RECENT_MAX);
    }
}

/// Preferências da interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InterfaceSettings {
    /// Tema claro do Sintonia (o padrão é o escuro).
    pub light_theme: bool,
    /// Mostrar o mixer de áudio ao lado das entradas.
    pub show_audio_mixer: bool,
    /// Mixer de áudio minimizado (só o master).
    pub audio_mixer_collapsed: bool,
    /// Pedir confirmação ao fechar com transmissão/gravação ativa.
    pub confirm_close_when_live: bool,
    /// Perguntar sempre antes de fechar o programa.
    pub confirm_close: bool,
    /// Áreas seguras e guia da vertical sobre o Preview/Output.
    pub safe_areas: crate::safe_area::SafeAreaSettings,
    /// Coluna central: botões que aparecem e relógios por fuso.
    pub center_column: crate::center_column::CenterColumn,
    /// Tela cheia de retorno (Output num monitor, projetor ou TV).
    pub fullscreen: FullscreenSettings,
    /// Altura do Preview/Output escolhida na divisória com as entradas, em
    /// milésimos da área entre o menu e a barra de baixo. `None` = automática
    /// (os monitores do maior tamanho que cabe).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_share: Option<u16>,
    /// Largura do mixer de áudio escolhida na divisória com as entradas, em
    /// pixels. `None` = a padrão. Na janela estreita o mixer encolhe, mas esta
    /// largura fica guardada e volta quando a janela alarga.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_mixer_width: Option<u16>,
}

/// Tela cheia de retorno: em qual monitor abre, o que mostra e se abre
/// sozinha ao iniciar o programa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FullscreenSettings {
    /// Abrir sozinha, em tela cheia, no monitor escolhido toda vez que o
    /// programa iniciar.
    pub open_on_start: bool,
    /// Numa janela comum, em vez de tela cheia num monitor.
    pub in_window: bool,
    /// Monitor escolhido, como o sistema o chama (`\\.\DISPLAY2`, `HDMI-1`)…
    pub monitor_system: String,
    /// …e o nome do aparelho ("DELL P2419H", "LG TV"): acha o mesmo monitor
    /// mesmo se a numeração do sistema mudar. Os dois vazios = ainda não
    /// escolhido (vai no primeiro monitor que não é o da janela principal).
    pub monitor_name: String,
    /// O que mostra ao abrir sozinha.
    pub show: crate::automation::TelaCheiaMostra,
    /// Entrada (pelo nome), quando `show` é uma entrada.
    pub input: String,
}

impl Default for InterfaceSettings {
    fn default() -> Self {
        Self {
            light_theme: false,
            show_audio_mixer: true,
            audio_mixer_collapsed: false,
            confirm_close_when_live: true,
            confirm_close: true,
            safe_areas: crate::safe_area::SafeAreaSettings::default(),
            center_column: crate::center_column::CenterColumn::default(),
            fullscreen: FullscreenSettings::default(),
            production_share: None,
            audio_mixer_width: None,
        }
    }
}

/// Configurações de áudio: loudness do master e monitor (fones/caixas do PC).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub loudness_standard: LoudnessStandard,
    /// Alvo usado quando o padrão é "Personalizado".
    pub custom_target: LoudnessTarget,
    pub loudness_mode: LoudnessMode,
    /// Medidor do master em LUFS (verdadeiro) ou só pico em dBFS.
    pub master_meter_lufs: bool,
    pub monitor: MonitorSettings,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            loudness_standard: LoudnessStandard::default(),
            custom_target: LoudnessTarget::default(),
            loudness_mode: LoudnessMode::default(),
            master_meter_lufs: true,
            monitor: MonitorSettings::default(),
        }
    }
}

impl AudioSettings {
    /// Configuração efetiva de loudness para o mixer.
    pub fn loudness_config(&self) -> LoudnessConfig {
        LoudnessConfig {
            standard: self.loudness_standard,
            target: self.loudness_standard.target(self.custom_target),
            mode: self.loudness_mode,
        }
    }
}

/// Monitor de áudio no computador (fones de ouvido / caixas de som).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    /// Ouvir o master no PC.
    pub enabled: bool,
    /// Nome do dispositivo de saída (`None` = padrão do sistema).
    pub device: Option<String>,
    /// Volume do monitor (linear, não afeta stream/gravação).
    pub volume: f32,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            device: None,
            volume: 1.0,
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
            audio: AudioSettings::default(),
            interface: InterfaceSettings::default(),
            overlays: OverlaySettings::default(),
            multicorder: MultiCorderSettings::default(),
            external: ExternalSettings::default(),
            presets: PresetSettings::default(),
            automation: crate::automation::AutomationSettings::default(),
            vertical: crate::vertical::VerticalSettings::default(),
            categories: crate::category::CategorySettings::default(),
            api: crate::api::ApiSettings::default(),
            gpu: crate::gpu::GpuSettings::default(),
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

    /// Pasta dos logs (um arquivo por dia) e dos relatórios de travamento:
    /// - Windows: `%LOCALAPPDATA%\Sintonia\Sintonia Stream\data\logs`
    /// - Linux: `~/.local/share/sintoniastream/logs`
    /// - macOS: `~/Library/Application Support/br.Sintonia.Sintonia-Stream/logs`
    pub fn logs_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("br", "Sintonia", "Sintonia Stream")
            .map(|dirs| dirs.data_local_dir().join("logs"))
    }

    /// Pasta dos perfis do navegador embutido (cookies, logins, cache): um
    /// `perfil-N` por entrada Navegador aberta ao mesmo tempo.
    pub fn browser_profiles_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("br", "Sintonia", "Sintonia Stream")
            .map(|dirs| dirs.data_local_dir().join("navegador"))
    }

    /// Pasta das imagens dos modelos do Composer importados de outro computador.
    pub fn model_images_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("br", "Sintonia", "Sintonia Stream")
            .map(|dirs| dirs.data_local_dir().join("modelos"))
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
        let mut settings: Self = toml::from_str(&text).map_err(|e| CoreError::InvalidSettings {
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
        settings.normalize();
        Ok(settings)
    }

    /// Ajusta configurações de versões anteriores ao formato atual (ex.: sempre
    /// `STREAM_DESTINATIONS` destinos — arquivos antigos tinham 3).
    pub fn normalize(&mut self) {
        self.stream
            .destinations
            .resize_with(STREAM_DESTINATIONS, StreamDestination::default);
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
    /// Nome dado pelo operador ("YouTube da igreja", "Facebook do pastor").
    pub name: String,
    pub enabled: bool,
    pub service: StreamService,
    pub protocol: StreamProtocol,
    /// URL do servidor (sem a chave).
    pub url: String,
    /// Chave de transmissão (nunca é exibida em logs).
    pub stream_key: String,
    pub encoder: EncoderSettings,
    /// Reconectar sozinho se a conexão cair.
    pub auto_reconnect: bool,
    /// Horizontal 16:9 ou vertical 9:16 (a saída vertical).
    pub format: crate::vertical::StreamFormat,
}

impl Default for StreamDestination {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: false,
            service: StreamService::Custom,
            protocol: StreamProtocol::Rtmp,
            url: String::new(),
            stream_key: String::new(),
            encoder: EncoderSettings {
                output_height: Some(1080),
                ..EncoderSettings::default()
            },
            auto_reconnect: true,
            format: crate::vertical::StreamFormat::default(),
        }
    }
}

impl fmt::Debug for StreamDestination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamDestination")
            .field("name", &self.name)
            .field("enabled", &self.enabled)
            .field("service", &self.service)
            .field("protocol", &self.protocol)
            .field("url", &self.url)
            .field("stream_key", &"<oculta>")
            .field("encoder", &self.encoder)
            .field("auto_reconnect", &self.auto_reconnect)
            .field("format", &self.format)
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

    /// URL segura para exibir/registrar: sem a chave e sem os segredos que
    /// vierem no próprio endereço (usuário/senha, chave no caminho, `streamid`).
    pub fn display_url(&self) -> String {
        if self.url.trim().is_empty() {
            "(sem URL)".to_owned()
        } else {
            crate::redact::safe_url(&self.url)
        }
    }

    /// Verdadeiro se há informação suficiente para transmitir.
    pub fn is_configured(&self) -> bool {
        !self.url.trim().is_empty()
    }

    /// Nome para mostrar: o que o operador deu ou "Destino N" (`index` começa em 0).
    pub fn label(&self, index: usize) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            format!("Destino {}", index + 1)
        } else {
            name.to_owned()
        }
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EncoderSettings {
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    pub keyframe_interval_s: u32,
    pub preset: EncoderPreset,
    /// Tenta usar encoder de hardware (NVENC, QuickSync, VideoToolbox, Media Foundation, VA).
    pub hardware: bool,
    /// Encoder específico escolhido pelo usuário (nome da fábrica GStreamer, ex.: `nvh264enc`).
    pub preferred_encoder: Option<String>,
    /// Altura da saída (ex.: 720). `None` = mesma resolução do projeto. Nunca aumenta.
    pub output_height: Option<u32>,
}

impl Default for EncoderSettings {
    fn default() -> Self {
        Self {
            video_bitrate_kbps: 4500,
            audio_bitrate_kbps: 160,
            keyframe_interval_s: 2,
            preset: EncoderPreset::Veryfast,
            hardware: false,
            preferred_encoder: None,
            output_height: None,
        }
    }
}

impl EncoderSettings {
    /// Resolução efetiva para um formato (mantém a proporção, nunca aumenta).
    /// `output_height` vale para o lado menor: "720p" é 1280×720 deitado e
    /// 720×1280 em pé (saída vertical).
    pub fn output_size(&self, format: &VideoFormat) -> (u32, u32) {
        let portrait = format.height > format.width;
        let (long, short) = if portrait {
            (format.height, format.width)
        } else {
            (format.width, format.height)
        };
        match self.output_height {
            Some(h) if h > 0 && h < short => {
                let l =
                    (f64::from(h) * f64::from(long) / f64::from(short) / 2.0).round() as u32 * 2;
                let (l, s) = (l.max(2), h - h % 2);
                if portrait { (s, l) } else { (l, s) }
            }
            _ => (format.width, format.height),
        }
    }

    /// Descrição curta, ex.: `1080p30 · H.264 6.000 kbps · AAC 160 kbps`.
    pub fn describe(&self, format: &VideoFormat) -> String {
        let (w, h) = self.output_size(format);
        let h = w.min(h);
        let fps = format.fps();
        let fps = if (fps - fps.round()).abs() < 0.01 {
            format!("{}", fps.round() as u32)
        } else {
            format!("{fps:.2}").replace('.', ",")
        };
        format!(
            "{h}p{fps} · H.264 {} kbps · AAC {} kbps",
            thousands(self.video_bitrate_kbps),
            self.audio_bitrate_kbps
        )
    }

    /// Aplica uma predefinição de qualidade (mantém encoder e keyframe).
    pub fn apply_preset(&mut self, preset: &QualityPreset) {
        self.output_height = preset.height;
        self.video_bitrate_kbps = preset.video_kbps;
        self.audio_bitrate_kbps = preset.audio_kbps;
    }

    /// Esta configuração corresponde exatamente à predefinição?
    pub fn matches(&self, preset: &QualityPreset) -> bool {
        self.output_height == preset.height
            && self.video_bitrate_kbps == preset.video_kbps
            && self.audio_bitrate_kbps == preset.audio_kbps
    }
}

/// Separador de milhar no estilo brasileiro (6000 → "6.000").
pub fn thousands(value: u32) -> String {
    let s = value.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Predefinição de qualidade (como as do vMix).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityPreset {
    pub label: &'static str,
    /// Altura da saída; `None` = igual ao projeto.
    pub height: Option<u32>,
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

/// Predefinições para transmissão.
pub const STREAM_QUALITY_PRESETS: [QualityPreset; 6] = [
    QualityPreset {
        label: "1080p · 6.000 kbps (YouTube/Facebook)",
        height: Some(1080),
        video_kbps: 6000,
        audio_kbps: 160,
    },
    QualityPreset {
        label: "1080p · 4.500 kbps",
        height: Some(1080),
        video_kbps: 4500,
        audio_kbps: 160,
    },
    QualityPreset {
        label: "720p · 4.500 kbps (Twitch)",
        height: Some(720),
        video_kbps: 4500,
        audio_kbps: 160,
    },
    QualityPreset {
        label: "720p · 3.000 kbps",
        height: Some(720),
        video_kbps: 3000,
        audio_kbps: 128,
    },
    QualityPreset {
        label: "480p · 1.500 kbps (internet fraca)",
        height: Some(480),
        video_kbps: 1500,
        audio_kbps: 128,
    },
    QualityPreset {
        label: "Igual ao projeto · 8.000 kbps",
        height: None,
        video_kbps: 8000,
        audio_kbps: 192,
    },
];

/// Predefinições para gravação.
pub const RECORD_QUALITY_PRESETS: [QualityPreset; 4] = [
    QualityPreset {
        label: "Máxima · igual ao projeto · 20.000 kbps",
        height: None,
        video_kbps: 20000,
        audio_kbps: 256,
    },
    QualityPreset {
        label: "Alta · igual ao projeto · 12.000 kbps",
        height: None,
        video_kbps: 12000,
        audio_kbps: 192,
    },
    QualityPreset {
        label: "Média · igual ao projeto · 8.000 kbps",
        height: None,
        video_kbps: 8000,
        audio_kbps: 192,
    },
    QualityPreset {
        label: "Leve · 720p · 4.000 kbps",
        height: Some(720),
        video_kbps: 4000,
        audio_kbps: 160,
    },
];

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

    /// Para que serve cada formato (exibido na janela Gravação).
    pub const fn hint(self) -> &'static str {
        match self {
            Self::Mp4 => "abre em qualquer lugar",
            Self::Mkv => "à prova de queda de energia",
            Self::Mov => "para edição no Mac",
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
    /// Modelo do nome do arquivo: `{data}`, `{hora}` e `{contador}`.
    pub file_name_template: String,
    /// Dividir em vários arquivos.
    pub split_enabled: bool,
    /// Duração de cada parte, em minutos.
    pub split_minutes: u32,
    /// Começar a gravar quando a transmissão começar.
    pub start_with_stream: bool,
    /// Avisar quando o disco tiver pouco espaço.
    pub warn_low_disk: bool,
    /// Camadas de overlay 1–4 que entram no arquivo. Desmarcada = gravação limpa
    /// sem ela (a transmissão e o Output continuam com todas).
    pub overlays: [bool; crate::overlay::OVERLAY_CHANNELS],
}

/// MultiCorder (como no vMix): grava o sinal cru de cada entrada marcada — sem
/// overlays nem efeitos — num arquivo próprio, além da gravação normal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiCorderSettings {
    pub directory: PathBuf,
    pub container: RecordingContainer,
    pub encoder: EncoderSettings,
    pub split_enabled: bool,
    pub split_minutes: u32,
    /// Gravar também o Output (com overlays), como mais um arquivo.
    pub include_output: bool,
    /// Nomes das entradas marcadas (as entradas existem só durante a sessão:
    /// a escolha fica pelo nome e vale de novo quando a entrada voltar).
    pub inputs: Vec<String>,
}

impl Default for MultiCorderSettings {
    fn default() -> Self {
        let rec = RecordingSettings::default();
        Self {
            directory: rec.directory.join("MultiCorder"),
            container: rec.container,
            encoder: rec.encoder,
            split_enabled: false,
            split_minutes: 60,
            include_output: false,
            inputs: Vec::new(),
        }
    }
}

/// Saída Externa (botão "Externa", como no vMix): o Output (ou uma entrada)
/// sem compressão para a rede (NDI, vários nomes ao mesmo tempo) e/ou para
/// placas Blackmagic DeckLink (SDI/HDMI) — uma saída por conector, cada uma
/// com formato e fonte próprios (DeckLink Duo/Quad).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, from = "ExternalFile")]
pub struct ExternalSettings {
    /// Saídas NDI (pelo menos uma, mesmo desligada).
    pub ndi: Vec<crate::ndi::NdiOutput>,
    /// Saídas SDI/HDMI (pelo menos uma, mesmo desligada).
    pub sdi: Vec<crate::sdi::SdiOutput>,
}

impl Default for ExternalSettings {
    fn default() -> Self {
        Self {
            ndi: vec![crate::ndi::NdiOutput::main()],
            sdi: vec![crate::sdi::SdiOutput::default()],
        }
    }
}

/// Como a Externa fica no arquivo, inclusive os formatos antigos (um NDI só:
/// `ndi_enabled`, `ndi_name`, `ndi_overlays`; uma saída SDI só:
/// `sdi_enabled`, `sdi_device`, `sdi_mode`, `sdi_overlays`).
#[derive(Deserialize)]
#[serde(default)]
struct ExternalFile {
    ndi: Option<Vec<crate::ndi::NdiOutput>>,
    ndi_enabled: bool,
    ndi_name: String,
    ndi_overlays: [bool; crate::overlay::OVERLAY_CHANNELS],
    sdi: Option<Vec<crate::sdi::SdiOutput>>,
    sdi_enabled: bool,
    sdi_device: u32,
    sdi_mode: String,
    sdi_overlays: [bool; crate::overlay::OVERLAY_CHANNELS],
}

impl Default for ExternalFile {
    fn default() -> Self {
        let ndi = crate::ndi::NdiOutput::main();
        let sdi = crate::sdi::SdiOutput::default();
        Self {
            ndi: None,
            ndi_enabled: ndi.enabled,
            ndi_name: ndi.name,
            ndi_overlays: ndi.overlays,
            sdi: None,
            sdi_enabled: sdi.enabled,
            sdi_device: sdi.device,
            sdi_mode: sdi.mode,
            sdi_overlays: sdi.overlays,
        }
    }
}

impl From<ExternalFile> for ExternalSettings {
    fn from(f: ExternalFile) -> Self {
        let mut ndi = f.ndi.unwrap_or_else(|| {
            vec![crate::ndi::NdiOutput {
                enabled: f.ndi_enabled,
                name: f.ndi_name,
                overlays: f.ndi_overlays,
                ..Default::default()
            }]
        });
        if ndi.is_empty() {
            ndi.push(crate::ndi::NdiOutput::main());
        }
        let mut sdi = f.sdi.unwrap_or_else(|| {
            vec![crate::sdi::SdiOutput {
                enabled: f.sdi_enabled,
                device: f.sdi_device,
                mode: f.sdi_mode,
                overlays: f.sdi_overlays,
                ..Default::default()
            }]
        });
        if sdi.is_empty() {
            sdi.push(crate::sdi::SdiOutput::default());
        }
        Self { ndi, sdi }
    }
}

/// Camadas marcadas como máscara (bit 0 = camada 1).
pub fn overlay_mask(layers: &[bool]) -> u8 {
    layers
        .iter()
        .enumerate()
        .filter(|(_, on)| **on)
        .fold(0, |m, (i, _)| m | (1 << i))
}

/// Abaixo deste espaço livre o operador é avisado.
pub const LOW_DISK_BYTES: u64 = 20 * 1024 * 1024 * 1024;

impl RecordingSettings {
    /// Camadas que entram na gravação como máscara (bit 0 = camada 1).
    pub fn overlay_mask(&self) -> u8 {
        overlay_mask(&self.overlays)
    }

    /// Nome do arquivo (sem extensão) a partir do modelo.
    /// `date` = `AAAA-MM-DD`, `time` = `HH-MM-SS`.
    pub fn render_file_name(&self, date: &str, time: &str, counter: u32) -> String {
        let template = if self.file_name_template.trim().is_empty() {
            "Sintonia {data} {hora}"
        } else {
            self.file_name_template.trim()
        };
        let name = template
            .replace("{data}", date)
            .replace("{hora}", time)
            .replace("{contador}", &format!("{counter:03}"));
        // Caracteres proibidos em nomes de arquivo no Windows/macOS/Linux.
        let clean: String = name
            .chars()
            .map(|c| {
                if "\\/:*?\"<>|".contains(c) || c.is_control() {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        let clean = clean.trim().trim_end_matches('.').to_owned();
        if clean.is_empty() {
            "Sintonia".to_owned()
        } else {
            clean
        }
    }

    /// Estimativa de horas de gravação que cabem em `free_bytes`.
    pub fn hours_for(&self, free_bytes: u64) -> f64 {
        let kbps = u64::from(self.encoder.video_bitrate_kbps + self.encoder.audio_bitrate_kbps);
        let bytes_per_hour = kbps * 1000 / 8 * 3600;
        if bytes_per_hour == 0 {
            0.0
        } else {
            free_bytes as f64 / bytes_per_hour as f64
        }
    }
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
                ..EncoderSettings::default()
            },
            file_name_template: "Sintonia {data} {hora}".to_owned(),
            split_enabled: false,
            split_minutes: 60,
            start_with_stream: false,
            warn_low_disk: true,
            overlays: [true; crate::overlay::OVERLAY_CHANNELS],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_single_outputs_become_the_first_of_each_list() {
        let old: Settings = toml::from_str(
            "[external]\nndi_enabled = false\nndi_name = \"Estúdio\"\n\
             ndi_overlays = [false, true, true, true]\nsdi_enabled = true\nsdi_device = 2\n\
             sdi_mode = \"1080i5994\"\nsdi_overlays = [true, false, true, true]\n",
        )
        .expect("antigo");
        assert_eq!(old.external.ndi.len(), 1);
        let ndi = &old.external.ndi[0];
        assert!(!ndi.enabled);
        assert_eq!(ndi.name, "Estúdio");
        assert_eq!(overlay_mask(&ndi.overlays), 0b1110);
        assert_eq!(ndi.fps, "auto");
        assert_eq!(old.external.sdi.len(), 1);
        let out = &old.external.sdi[0];
        assert!(out.enabled);
        assert_eq!((out.device, out.mode.as_str()), (2, "1080i5994"));
        assert_eq!(overlay_mask(&out.overlays), 0b1101);
        // Sem nada da Externa: uma saída desligada, no formato do projeto.
        let empty: Settings = toml::from_str("").expect("vazio");
        assert_eq!(empty.external, ExternalSettings::default());
        // O novo formato volta igual depois de salvo.
        let mut s = Settings::default();
        s.external.sdi.push(crate::sdi::SdiOutput {
            enabled: true,
            name: "Telão".into(),
            device: 1,
            persistent_id: 77,
            mode: "2160p30".into(),
            ten_bit: true,
            source: crate::sdi::ExternalSource::Entrada,
            input: "Câmera 1".into(),
            ..Default::default()
        });
        s.external.ndi.push(crate::ndi::NdiOutput {
            enabled: true,
            name: "Retorno".into(),
            source: crate::sdi::ExternalSource::Entrada,
            input: "Câmera 2".into(),
            height: 720,
            fps: "15".into(),
            ..Default::default()
        });
        let text = toml::to_string(&s).expect("salva");
        assert!(!text.contains("sdi_enabled"), "{text}");
        assert!(!text.contains("ndi_enabled"), "{text}");
        let back: Settings = toml::from_str(&text).expect("lê");
        assert_eq!(back.external, s.external);
    }

    #[test]
    fn old_settings_get_five_destinations() {
        let dir = std::env::temp_dir().join(format!("sintonia-norm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("pasta");
        let path = dir.join("settings.toml");
        let mut old = Settings::default();
        old.stream.destinations.truncate(3);
        old.stream.destinations[0].url = "rtmp://exemplo/live".into();
        std::fs::write(&path, toml::to_string(&old).expect("toml")).expect("grava");
        let loaded = Settings::load(&path).expect("carrega");
        assert_eq!(loaded.stream.destinations.len(), STREAM_DESTINATIONS);
        assert_eq!(loaded.stream.destinations[0].url, "rtmp://exemplo/live");
        let _ = std::fs::remove_dir_all(dir);
    }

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
    fn fullscreen_monitor_survives_save_and_old_files() {
        let mut s = Settings::default();
        s.interface.fullscreen = FullscreenSettings {
            open_on_start: true,
            in_window: false,
            monitor_system: r"\\.\DISPLAY2".into(),
            monitor_name: "LG TV".into(),
            show: crate::automation::TelaCheiaMostra::Preview,
            input: String::new(),
        };
        let text = toml::to_string(&s).expect("salvar");
        let back: Settings = toml::from_str(&text).expect("ler");
        assert_eq!(back.interface.fullscreen, s.interface.fullscreen);
        // Arquivo de antes (sem a seção): nada escolhido, não abre sozinha.
        let old: Settings = toml::from_str("[interface]\nlight_theme = true\n").expect("antigo");
        assert_eq!(old.interface.fullscreen, FullscreenSettings::default());
        assert!(!old.interface.fullscreen.open_on_start);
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

    /// Usuário, senha e `streamid` no próprio endereço não aparecem no que vai
    /// para a tela e o log.
    #[test]
    fn display_url_hides_secrets_inside_the_address() {
        let d = StreamDestination {
            protocol: StreamProtocol::Srt,
            url: "srt://host:8890?streamid=publish:live/k:usuario:senha1".into(),
            ..Default::default()
        };
        assert_eq!(d.display_url(), "srt://host:8890?streamid=•••");
        let d = StreamDestination {
            url: "rtmp://usuario:senha1@host/live".into(),
            ..Default::default()
        };
        assert_eq!(d.display_url(), "rtmp://host/live");
    }

    #[test]
    fn file_name_template_and_sanitization() {
        let mut r = RecordingSettings::default();
        assert_eq!(
            r.render_file_name("2026-12-01", "14-30-00", 1),
            "Sintonia 2026-12-01 14-30-00"
        );
        r.file_name_template = "Culto {data} #{contador}: parte/1?".into();
        assert_eq!(
            r.render_file_name("2026-12-01", "14-30-00", 7),
            "Culto 2026-12-01 #007- parte-1-"
        );
        r.file_name_template = "   ".into();
        assert!(r.render_file_name("d", "h", 1).starts_with("Sintonia"));
    }

    #[test]
    fn output_size_keeps_aspect_and_never_upscales() {
        let mut e = EncoderSettings {
            output_height: Some(720),
            ..Default::default()
        };
        assert_eq!(e.output_size(&VideoFormat::FHD_1080P30), (1280, 720));
        e.output_height = Some(1080);
        assert_eq!(e.output_size(&VideoFormat::HD_720P30), (1280, 720));
        e.output_height = None;
        assert_eq!(e.output_size(&VideoFormat::FHD_1080P30), (1920, 1080));
    }

    #[test]
    fn presets_and_description() {
        let mut e = EncoderSettings::default();
        e.apply_preset(&STREAM_QUALITY_PRESETS[0]);
        assert!(e.matches(&STREAM_QUALITY_PRESETS[0]));
        assert_eq!(
            e.describe(&VideoFormat::FHD_1080P30),
            "1080p30 · H.264 6.000 kbps · AAC 160 kbps"
        );
        assert_eq!(thousands(20000), "20.000");
        assert_eq!(thousands(950), "950");
    }

    #[test]
    fn recording_hours_estimate() {
        let r = RecordingSettings::default(); // 12.192 kbps ≈ 5,49 GB/h
        let hours = r.hours_for(412 * 1_000_000_000);
        assert!((hours - 75.0).abs() < 1.0, "{hours}");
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
