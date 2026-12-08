//! Snapshots de estado consumidos pela interface.
//!
//! São cópias baratas, tiradas a cada repintura da UI; nenhuma referência
//! aos objetos internos da engine vaza para a interface.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::ids::InputId;
use crate::loudness::LoudnessStatus;
use crate::transition::TransitionKind;

/// Tipo de entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKind {
    /// Arquivo de vídeo (com ou sem áudio).
    Video,
    /// Imagem estática (PNG, JPG...).
    Image,
    /// Arquivo somente de áudio.
    Audio,
    /// Câmera USB, câmera virtual ou placa de captura genérica (ao vivo).
    Camera,
    /// Placa Blackmagic (DeckLink, UltraStudio, Intensity), com áudio embutido.
    Blackmagic,
    /// Fonte NDI da rede, com áudio embutido.
    Ndi,
    /// Microfone ou linha: entrada P2, USB, placa de som ou interface ASIO.
    AudioDevice,
    /// Gerador de teste: barras de cor e/ou tom de 1 kHz.
    Generator,
    /// Stream da rede: SRT, RTMP, RTSP, HLS, HTTP, UDP.
    Stream,
    /// Título (modelo do Composer) com texto editável e fontes de dados.
    Title,
    /// Tela do computador (um monitor inteiro).
    Screen,
    /// Página da web (Chromium embutido): sites, YouTube, gráficos em HTML.
    Browser,
}

impl InputKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Vídeo",
            Self::Image => "Imagem",
            Self::Audio => "Áudio",
            Self::Camera => "Câmera",
            Self::Blackmagic => "Blackmagic",
            Self::Ndi => "NDI",
            Self::AudioDevice => "Microfone",
            Self::Generator => "Gerador",
            Self::Stream => "Stream",
            Self::Title => "Título",
            Self::Screen => "Tela",
            Self::Browser => "Navegador",
        }
    }

    /// Fonte ao vivo: sempre rodando, sem play/pause, seek nem loop.
    pub const fn is_live(self) -> bool {
        matches!(
            self,
            Self::Camera
                | Self::Blackmagic
                | Self::Ndi
                | Self::AudioDevice
                | Self::Generator
                | Self::Stream
                | Self::Title
                | Self::Screen
                | Self::Browser
        )
    }

    /// O MultiCorder grava só o que é ao vivo e não volta: câmeras, placas
    /// Blackmagic, NDI e streams (arquivos, títulos e imagens já existem).
    pub const fn multicorder_records(self) -> bool {
        matches!(
            self,
            Self::Camera | Self::Blackmagic | Self::Ndi | Self::Stream
        )
    }

    /// Tem linha do tempo (barra de progresso, seek, loop).
    pub const fn has_timeline(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }
}

/// Estado de reprodução de uma entrada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackState {
    Loading,
    Paused,
    Playing,
    Ended,
    Error(String),
}

impl PlaybackState {
    pub fn is_playing(&self) -> bool {
        matches!(self, Self::Playing)
    }
}

/// Informações de uma entrada para a interface.
#[derive(Debug, Clone)]
pub struct InputInfo {
    pub id: InputId,
    /// Número exibido (1, 2, 3...).
    pub number: usize,
    pub title: String,
    pub path: PathBuf,
    pub kind: InputKind,
    pub state: PlaybackState,
    pub position: Option<Duration>,
    pub duration: Option<Duration>,
    pub looping: bool,
    pub has_audio: bool,
    pub has_video: bool,
    pub volume: f32,
    /// Ganho de entrada (dB) e modo dos canais (aba Áudio).
    pub gain_db: f32,
    pub channel_mode: crate::audio::ChannelMode,
    pub muted: bool,
    pub audio_follow_video: bool,
    pub levels: [f32; 2],
    /// Dispositivo de captura (nome e API), para entradas ao vivo.
    pub device: Option<String>,
    /// Esta entrada usa o áudio de outra entrada (ex.: câmera + microfone).
    pub audio_from: Option<InputId>,
    /// Entradas que usam o áudio desta (ex.: as câmeras deste microfone).
    pub audio_users: Vec<InputId>,
    /// Título: leva ao ar o som das entradas que aparecem nas camadas Entrada
    /// do modelo (câmeras lado a lado com o som delas).
    pub layers_audio: bool,
    /// Caixa recolhida na lista (botão direito no título, como no vMix).
    pub collapsed: bool,
    /// Trecho marcado do vídeo/áudio (Mark In / Mark Out): toca só entre as
    /// marcas; o fim (ou a volta do loop) é na marca de saída.
    pub mark_in: Option<Duration>,
    pub mark_out: Option<Duration>,
    /// Categoria (0–5), como no vMix.
    pub category: Option<u8>,
    /// O que o clique na caixa da entrada faz (Preview, Cut, efeito…).
    pub click: crate::transition::ClickAction,
}

impl InputInfo {
    /// Início do trecho que toca: o Mark In, ou o começo do arquivo.
    pub fn play_start(&self) -> Duration {
        self.mark_in.unwrap_or_default()
    }

    /// Fim do trecho que toca: o Mark Out, ou a duração do arquivo.
    pub fn play_end(&self) -> Option<Duration> {
        self.mark_out.or(self.duration)
    }

    /// Tamanho do trecho (do Mark In ao Mark Out).
    pub fn play_length(&self) -> Option<Duration> {
        Some(self.play_end()?.saturating_sub(self.play_start()))
    }

    /// Quanto do trecho já tocou.
    pub fn elapsed(&self) -> Option<Duration> {
        Some(self.position?.saturating_sub(self.play_start()))
    }

    /// Quanto falta para o trecho acabar (no Mark Out, se houver).
    pub fn remaining(&self) -> Option<Duration> {
        Some(self.play_end()?.saturating_sub(self.position?))
    }
}

/// Estado de uma saída (stream ou gravação).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum OutputState {
    #[default]
    Idle,
    Starting,
    Running {
        since: Instant,
    },
    Stopping,
    Error(String),
}

impl OutputState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running { .. } | Self::Stopping)
    }

    /// Tempo no ar, se estiver rodando.
    pub fn elapsed(&self) -> Option<Duration> {
        match self {
            Self::Running { since } => Some(since.elapsed()),
            _ => None,
        }
    }
}

/// Informações de uma saída para a interface.
#[derive(Debug, Clone, Default)]
pub struct OutputInfo {
    pub state: OutputState,
    /// Descrição segura (URL sem chave, caminho do arquivo...).
    pub detail: String,
    /// Encoder de vídeo em uso (ex.: `x264 (software)`).
    pub encoder: Option<String>,
    /// Taxa de envio medida (kbps).
    pub bitrate_kbps: Option<u32>,
    /// Quadros descartados por fila cheia (rede/encoder lentos).
    pub dropped_frames: u64,
    /// Atraso acumulado na fila de envio (segundos).
    pub queue_seconds: Option<f32>,
    /// Aviso extra (ex.: "reconectando em 5 s · tentativa 2").
    pub note: Option<String>,
}

/// Transição em andamento.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionStatus {
    pub kind: TransitionKind,
    /// Progresso de 0.0 a 1.0.
    pub progress: f32,
    /// Verdadeiro se controlada pela T-bar.
    pub manual: bool,
}

/// Estatísticas de renderização do mixer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MixerStats {
    /// Quadros por segundo efetivamente renderizados.
    pub fps: f32,
    /// Tempo médio de renderização de um quadro (ms).
    pub render_time_ms: f32,
    /// Quadros descartados por atraso.
    pub dropped_frames: u64,
    /// Total de quadros renderizados.
    pub frame_count: u64,
}

/// Estado do mixer (Preview/Program).
#[derive(Debug, Clone, Default)]
pub struct MixerStatus {
    pub preview: Option<InputId>,
    pub program: Option<InputId>,
    pub transition: Option<TransitionStatus>,
    /// Fade To Black ativo (ou em andamento).
    pub ftb_active: bool,
    /// Nível do FTB: 0 = normal, 1 = totalmente preto.
    pub ftb_level: f32,
    /// Nível do master `[E, D]` (linear).
    pub master_levels: [f32; 2],
    pub master_volume: f32,
    pub master_muted: bool,
    /// Loudness medido no master (BS.1770).
    pub loudness: LoudnessStatus,
    pub stats: MixerStats,
    /// As camadas de overlay por cima do Output (1 a 4).
    pub overlays: [OverlayLayerStatus; crate::overlay::OVERLAY_CHANNELS],
}

/// Uma camada de overlay vista pelo mixer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OverlayLayerStatus {
    /// Entrada no Output nesta camada (entrando, no ar ou saindo).
    pub input: Option<InputId>,
    /// 0 = fora do ar, 1 = no ar (passa pelos valores durante o efeito).
    pub level: f32,
    /// Saindo do ar (efeito de saída em curso).
    pub leaving: bool,
    /// Entrada só no Preview nesta camada (entra no Output na próxima transição).
    pub preview: Option<InputId>,
    /// Há quanto tempo está no ar (s).
    pub on_air_secs: u64,
    /// Travada nas Configurações: só a automação e a PlayList mexem (preenchido pela engine).
    pub locked: bool,
}

impl OverlayLayerStatus {
    /// A camada tem algo no Output (no ar ou entrando/saindo).
    pub fn is_busy(&self) -> bool {
        self.input.is_some()
    }
}
