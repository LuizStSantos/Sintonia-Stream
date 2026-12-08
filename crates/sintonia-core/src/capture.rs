//! Dispositivos de captura e pedidos de entrada ao vivo.
//!
//! Descrição neutra (sem GStreamer): a interface lista [`CaptureDevice`]s e
//! monta um [`CaptureRequest`]; a engine traduz para os elementos de cada SO.

use parking_lot::{Mutex, MutexGuard};

use crate::camera::{CameraMode, CameraSetting};
use crate::ids::InputId;
use crate::state::InputKind;

/// Trava do processo inteiro para ligar e desligar monitores de dispositivos.
///
/// Os provedores de dispositivos do GStreamer (WASAPI, Media Foundation, KS,
/// DeckLink, V4L2, PulseAudio…) são objetos únicos no processo, usados por
/// todos os monitores: o das câmeras e microfones (`sintonia-media`) e o das
/// saídas de áudio (`sintonia-output`). Ligar e desligar o mesmo provedor em
/// duas threads ao mesmo tempo corrompia o heap no Windows; quem chama
/// `start`/`stop` de um monitor segura esta trava. Ligar pode levar segundos:
/// nunca na thread da interface.
pub fn device_monitor_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
}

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
    /// Câmeras: os modos que ela anuncia (tamanho, fps, formato). Vazio se
    /// ela não informa (abre como o sistema decidir).
    pub modes: Vec<CameraMode>,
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
    /// Dispositivo pela [`CaptureDevice::key`]. Câmera: formato automático.
    Device(String),
    /// Câmera (USB, virtual, placa de captura genérica) com tamanho, fps e
    /// formato escolhidos ([`CameraSetting::AUTO`] = o melhor para o projeto).
    Camera { key: String, setting: CameraSetting },
    /// Barras de cor (gerador de teste).
    ColorBars,
    /// Stream da rede (`srt://`, `rtmp://`, `rtsp://`, `http(s)://…m3u8`, `udp://`).
    Url(String),
    /// Fonte NDI digitada pelo nome ("MÁQUINA (Fonte)") e/ou endereço IP:porta,
    /// para quando ela não aparece na lista.
    NdiSource { name: String, address: String },
    /// Tela do computador: `monitor` começa em 0; `cursor` mostra o ponteiro.
    Screen { monitor: u32, cursor: bool },
    /// Placa Blackmagic com formato do sinal e conexão escolhidos (placas que não
    /// detectam o formato sozinhas, como a Intensity Pro). Vazio = automático.
    Blackmagic {
        key: String,
        mode: String,
        connection: String,
    },
    /// Página da web no navegador embutido. `width`/`height` 0 = tamanho do
    /// projeto; `transparent` = fundo transparente (gráficos em HTML).
    Browser {
        url: String,
        width: u32,
        height: u32,
        transparent: bool,
    },
}

/// Formatos de sinal das placas Blackmagic: (nome no GStreamer, rótulo).
pub const BLACKMAGIC_MODES: &[(&str, &str)] = &[
    ("", "Automático (a placa detecta)"),
    ("1080i5994", "1080i 59,94"),
    ("1080i50", "1080i 50"),
    ("1080i60", "1080i 60"),
    ("1080p2997", "1080p 29,97"),
    ("1080p30", "1080p 30"),
    ("1080p25", "1080p 25"),
    ("1080p2398", "1080p 23,98"),
    ("1080p24", "1080p 24"),
    ("1080p5994", "1080p 59,94"),
    ("1080p60", "1080p 60"),
    ("1080p50", "1080p 50"),
    ("720p5994", "720p 59,94"),
    ("720p60", "720p 60"),
    ("720p50", "720p 50"),
    ("2160p2997", "2160p (4K) 29,97"),
    ("2160p30", "2160p (4K) 30"),
    ("2160p25", "2160p (4K) 25"),
    ("2160p5994", "2160p (4K) 59,94"),
    ("2160p60", "2160p (4K) 60"),
    ("2160p50", "2160p (4K) 50"),
    ("ntsc", "NTSC (480i)"),
    ("pal", "PAL (576i)"),
];

/// Conexões de entrada das placas Blackmagic: (nome no GStreamer, rótulo).
pub const BLACKMAGIC_CONNECTIONS: &[(&str, &str)] = &[
    ("", "Automática"),
    ("hdmi", "HDMI"),
    ("sdi", "SDI"),
    ("component", "Componente"),
    ("composite", "Composto"),
    ("svideo", "S-Vídeo"),
];

/// Rótulo de um formato/conexão da Blackmagic pelo nome do GStreamer.
pub fn blackmagic_label(list: &[(&str, &'static str)], nick: &str) -> &'static str {
    list.iter()
        .find(|(n, _)| *n == nick)
        .map_or("Automático", |(_, l)| l)
}

/// Protocolos aceitos como entrada de stream.
pub const STREAM_SCHEMES: &[&str] = &[
    "srt", "rtmp", "rtmps", "rtsp", "rtsps", "http", "https", "udp", "rtp", "file",
];

/// Confere um endereço de stream; devolve a mensagem de erro para o operador.
pub fn validate_stream_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err("use um endereço completo, ex.: srt://192.168.0.10:9000".into());
    };
    let scheme = scheme.to_ascii_lowercase();
    if !STREAM_SCHEMES.contains(&scheme.as_str()) {
        return Err(format!(
            "protocolo \"{scheme}\" não suportado (use SRT, RTMP, RTSP, HLS/HTTP ou UDP)"
        ));
    }
    if rest.trim().is_empty() {
        return Err("falta o endereço depois de ://".into());
    }
    Ok(())
}

/// Tipo de stream reconhecido pelo endereço, para mostrar ao operador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamKind {
    /// "SRT", "RTMP", "RTSP", "HLS"...
    pub protocol: &'static str,
    /// O que vai acontecer: "recebendo na porta 9000 (o OBS envia para cá)".
    pub detail: String,
}

/// Servidor e porta do endereço, sem usuário/senha e sem o caminho (que pode
/// ter a chave do stream).
fn host_port(rest: &str) -> (String, Option<u16>) {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or_default();
    match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => {
            (h.to_owned(), p.parse().ok())
        }
        _ => (authority.to_owned(), None),
    }
}

/// Reconhece o tipo do stream pelo endereço (com protocolo).
pub fn describe_stream_url(url: &str) -> Result<StreamKind, String> {
    validate_stream_url(url)?;
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let scheme = scheme.to_ascii_lowercase();
    let lower = rest.to_ascii_lowercase();
    let (host, port) = host_port(rest);
    let at = |default: Option<u16>| match (host.is_empty(), port.or(default)) {
        (false, Some(p)) => format!("{host}:{p}"),
        (false, None) => host.clone(),
        (true, Some(p)) => format!("porta {p}"),
        (true, None) => "?".into(),
    };
    let kind = match scheme.as_str() {
        "srt" => {
            let listener = host.is_empty()
                || host == "0.0.0.0"
                || lower.contains("mode=listener")
                || lower.contains("mode=server");
            if listener {
                StreamKind {
                    protocol: "SRT",
                    detail: format!(
                        "recebendo na porta {} (o OBS/encoder envia para este computador)",
                        port.map_or_else(|| "?".to_owned(), |p| p.to_string())
                    ),
                }
            } else {
                StreamKind {
                    protocol: "SRT",
                    detail: format!("buscando de {}", at(None)),
                }
            }
        }
        "rtmp" | "rtmps" => StreamKind {
            protocol: if scheme == "rtmps" { "RTMPS" } else { "RTMP" },
            detail: format!(
                "buscando do servidor {}",
                at((scheme == "rtmp").then_some(1935))
            ),
        },
        "rtsp" | "rtsps" => StreamKind {
            protocol: "RTSP",
            detail: format!(
                "câmera IP / servidor {}",
                at((scheme == "rtsp").then_some(554))
            ),
        },
        "http" | "https" if lower.contains(".m3u8") => StreamKind {
            protocol: "HLS",
            detail: format!("lista .m3u8 de {host}"),
        },
        "http" | "https" if lower.contains(".mpd") => StreamKind {
            protocol: "DASH",
            detail: format!("manifesto .mpd de {host}"),
        },
        "http" | "https" => StreamKind {
            protocol: "HTTP",
            detail: format!("vídeo/stream da web em {host}"),
        },
        "udp" => {
            let multicast = host
                .split('.')
                .next()
                .and_then(|o| o.parse::<u8>().ok())
                .is_some_and(|o| (224..=239).contains(&o));
            StreamKind {
                protocol: "UDP",
                detail: if multicast {
                    format!("MPEG-TS em multicast {}", at(None))
                } else {
                    format!(
                        "MPEG-TS recebido na porta {}",
                        port.map_or_else(|| "?".to_owned(), |p| p.to_string())
                    )
                },
            }
        }
        "rtp" => StreamKind {
            protocol: "RTP",
            detail: format!(
                "recebido na porta {}",
                port.map_or_else(|| "?".to_owned(), |p| p.to_string())
            ),
        },
        _ => StreamKind {
            protocol: "Arquivo",
            detail: "arquivo local".into(),
        },
    };
    Ok(kind)
}

/// Endereço sem protocolo ("192.168.0.50:554/stream1"): adivinha pelo jeito
/// (porta conhecida, .m3u8) e devolve o endereço completo para o operador usar.
pub fn guess_stream_url(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.contains("://") {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains(".m3u8") || lower.contains(".mpd") {
        return Some(format!("https://{url}"));
    }
    let (_, port) = host_port(url);
    let scheme = match port? {
        554 | 8554 => "rtsp",
        1935 => "rtmp",
        9000 | 9998 | 9999 | 10000 | 10080 => "srt",
        1234 | 5000 | 5004 => "udp",
        80 | 8080 => "http",
        443 => "https",
        _ => return None,
    };
    Some(format!("{scheme}://{url}"))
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
        match &self.video {
            Some(VideoChoice::Url(url)) if validate_stream_url(url).is_err() => return false,
            Some(VideoChoice::NdiSource { name, address })
                if name.trim().is_empty() && address.trim().is_empty() =>
            {
                return false;
            }
            _ => {}
        }
        match (&self.video, &self.audio) {
            (None, AudioChoice::None | AudioChoice::Embedded | AudioChoice::Input(_)) => false,
            (None, _) | (Some(_), _) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stream_type_is_recognized_from_the_address() {
        let k = |u: &str| super::describe_stream_url(u).expect(u);
        assert_eq!(k("srt://:9000").protocol, "SRT");
        assert!(
            k("srt://:9000")
                .detail
                .starts_with("recebendo na porta 9000")
        );
        assert!(
            k("srt://0.0.0.0:9000?mode=listener")
                .detail
                .contains("recebendo")
        );
        assert_eq!(k("srt://10.0.0.5:9000").detail, "buscando de 10.0.0.5:9000");
        assert_eq!(
            k("rtmp://servidor.com/live/CHAVE").detail,
            "buscando do servidor servidor.com:1935"
        );
        // Usuário e senha da câmera nunca aparecem.
        let rtsp = k("rtsp://admin:senha@192.168.0.50/stream1");
        assert_eq!(rtsp.protocol, "RTSP");
        assert_eq!(rtsp.detail, "câmera IP / servidor 192.168.0.50:554");
        assert!(!rtsp.detail.contains("senha"));
        assert_eq!(k("https://cdn.exemplo.com/live/index.m3u8").protocol, "HLS");
        assert_eq!(k("https://exemplo.com/video.mp4").protocol, "HTTP");
        assert!(k("udp://239.0.0.1:1234").detail.contains("multicast"));
        assert!(k("udp://:5000").detail.contains("porta 5000"));
        assert!(super::describe_stream_url("ftp://x").is_err());
    }

    #[test]
    fn missing_protocol_is_guessed_by_port() {
        let g = super::guess_stream_url;
        assert_eq!(
            g("192.168.0.50:554/stream1").as_deref(),
            Some("rtsp://192.168.0.50:554/stream1")
        );
        assert_eq!(
            g("servidor.com:1935/live").as_deref(),
            Some("rtmp://servidor.com:1935/live")
        );
        assert_eq!(g("10.0.0.5:9000").as_deref(), Some("srt://10.0.0.5:9000"));
        assert_eq!(
            g("cdn.com/a/index.m3u8").as_deref(),
            Some("https://cdn.com/a/index.m3u8")
        );
        assert_eq!(g("rtsp://ja.tem/protocolo"), None);
        assert_eq!(g("sem-porta"), None);
    }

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
    fn stream_urls() {
        assert!(validate_stream_url("srt://192.168.0.10:9000").is_ok());
        assert!(validate_stream_url("srt://:9000?mode=listener").is_ok());
        assert!(validate_stream_url("https://exemplo.com/ao-vivo.m3u8").is_ok());
        assert!(validate_stream_url("RTSP://camera.local/stream1").is_ok());
        assert!(validate_stream_url("192.168.0.10:9000").is_err());
        assert!(validate_stream_url("ftp://x").is_err());
        assert!(validate_stream_url("srt://").is_err());
        let r = CaptureRequest {
            video: Some(VideoChoice::Url("rtmp://servidor/app/chave".into())),
            audio: AudioChoice::Embedded,
            title: None,
        };
        assert!(r.is_valid());
        let ndi = CaptureRequest {
            video: Some(VideoChoice::NdiSource {
                name: " ".into(),
                address: String::new(),
            }),
            audio: AudioChoice::Embedded,
            title: None,
        };
        assert!(!ndi.is_valid());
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
