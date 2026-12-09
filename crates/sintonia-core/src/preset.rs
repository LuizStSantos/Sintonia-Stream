//! Preset: a "base" de uma produção num arquivo (como o *Save Preset* do vMix).
//!
//! Guarda as entradas na ordem (vídeos, imagens, áudios, câmeras, Blackmagic,
//! NDI, streams, microfones, gerador e títulos), as propriedades de cada uma
//! (nome, loop, volume, mudo, áudio automático, áudio de outra entrada), o que
//! estava no Preview e no Output e a PlayList. Abrir o preset recria tudo, para
//! quem usa as mesmas câmeras e VTs todo dia.
//!
//! Guarda também o **projeto** (formato de vídeo, transições, destinos de
//! transmissão, gravação, MultiCorder, Externa, efeitos das camadas de overlay e
//! loudness) e as **regras de automação**: abrir o preset deixa a produção do
//! jeito que estava.
//!
//! O arquivo é TOML legível (extensão `.sintonia`). Entradas se referem umas às
//! outras pela posição na lista (`audio_from`, itens da PlayList), não por ids,
//! que mudam a cada abertura. A chave de transmissão nunca entra aqui: ao abrir,
//! vale a chave já salva neste computador para o mesmo servidor.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audio::ChannelMode;
use crate::automation::AutomationSettings;
use crate::camera::CameraSetting;
use crate::error::{CoreError, CoreResult};
use crate::format::VideoFormat;
use crate::look::InputLook;
use crate::loudness::{LoudnessMode, LoudnessStandard, LoudnessTarget};
use crate::ndi::NdiQuality;
use crate::overlay::{FieldBinding, OVERLAY_CHANNELS, OverlayChannelConfig};
use crate::settings::{
    ExternalSettings, MultiCorderSettings, RecordingSettings, Settings, StreamSettings,
};
use crate::transition::{ClickAction, TransitionConfig};

/// Extensão dos arquivos de preset.
pub const PRESET_EXTENSION: &str = "sintonia";

/// Versão do formato gravado.
pub const PRESET_VERSION: u32 = 1;

/// Uma produção salva.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub version: u32,
    pub inputs: Vec<PresetInput>,
    /// Posição (na lista `inputs`) da entrada no Preview.
    pub preview: Option<usize>,
    /// Posição da entrada no Output.
    pub program: Option<usize>,
    /// As PlayLists, com os nomes que o operador deu.
    pub playlists: Vec<PresetPlaylist>,
    /// PlayList escolhida (posição em `playlists`).
    pub playlist_selected: usize,
    /// Formato antigo (uma PlayList só): lido e convertido em `playlists`.
    #[serde(skip_serializing)]
    pub playlist: PresetPlaylist,
    /// Projeto: formato, transições, saídas... (`None` em presets antigos: abrir
    /// não mexe nas configurações).
    #[serde(rename = "projeto")]
    pub project: Option<PresetProject>,
    /// Regras de automação (`None` em presets antigos).
    #[serde(rename = "automacao")]
    pub automation: Option<AutomationSettings>,
}

/// O que muda de produção para produção, guardado no preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetProject {
    pub video: VideoFormat,
    pub quick_play: TransitionConfig,
    pub transitions: [TransitionConfig; 4],
    pub ftb_duration_ms: u32,
    /// Destinos de transmissão, **sem as chaves**.
    pub stream: StreamSettings,
    /// Quais destinos tinham chave ao salvar (para avisar se faltar aqui).
    pub stream_had_key: Vec<bool>,
    pub recording: RecordingSettings,
    pub multicorder: MultiCorderSettings,
    pub external: ExternalSettings,
    pub overlay_channels: [OverlayChannelConfig; OVERLAY_CHANNELS],
    pub loudness_standard: LoudnessStandard,
    pub loudness_target: LoudnessTarget,
    pub loudness_mode: LoudnessMode,
    /// Saída vertical 9:16 (modelo, fundo, camadas, gravar junto).
    pub vertical: crate::vertical::VerticalSettings,
    /// Nomes das categorias de entradas.
    #[serde(rename = "categorias")]
    pub categories: crate::category::CategorySettings,
}

impl Default for PresetProject {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl PresetProject {
    /// O projeto das configurações atuais (as chaves de transmissão ficam de fora).
    pub fn from_settings(s: &Settings) -> Self {
        let mut stream = s.stream.clone();
        let stream_had_key = stream
            .destinations
            .iter()
            .map(|d| !d.stream_key.is_empty())
            .collect();
        for d in &mut stream.destinations {
            d.stream_key.clear();
        }
        Self {
            video: s.video,
            quick_play: s.quick_play,
            transitions: s.transitions,
            ftb_duration_ms: s.ftb_duration_ms,
            stream,
            stream_had_key,
            recording: s.recording.clone(),
            multicorder: s.multicorder.clone(),
            external: s.external.clone(),
            overlay_channels: s.overlays.channels,
            loudness_standard: s.audio.loudness_standard,
            loudness_target: s.audio.custom_target,
            loudness_mode: s.audio.loudness_mode,
            vertical: s.vertical.clone(),
            categories: s.categories.clone(),
        }
    }

    /// Aplica o projeto em `s`. Mantém as chaves de transmissão já salvas para o
    /// mesmo servidor e as pastas de gravação deste computador quando as do
    /// preset não existem aqui. Devolve avisos para o operador.
    pub fn apply_to(&self, s: &mut Settings) -> Vec<String> {
        let mut notes = Vec::new();
        s.video = self.video;
        s.quick_play = self.quick_play;
        s.transitions = self.transitions;
        s.ftb_duration_ms = self.ftb_duration_ms;

        let old = std::mem::take(&mut s.stream.destinations);
        let mut stream = self.stream.clone();
        for (i, d) in stream.destinations.iter_mut().enumerate() {
            let same = |o: &&crate::settings::StreamDestination| {
                o.url.trim() == d.url.trim() && !d.url.trim().is_empty()
            };
            d.stream_key = old
                .get(i)
                .filter(same)
                .or_else(|| old.iter().find(same))
                .map(|o| o.stream_key.clone())
                .unwrap_or_default();
            let had_key = self.stream_had_key.get(i).copied().unwrap_or(false);
            if d.enabled && had_key && d.stream_key.is_empty() {
                notes.push(format!(
                    "Transmissão: o destino {} está sem a chave — digite em Configurações → \
                     Transmissão (a chave não fica no preset).",
                    i + 1
                ));
            }
        }
        s.stream = stream;
        s.normalize();

        let dir = s.recording.directory.clone();
        s.recording = self.recording.clone();
        if !self.recording.directory.exists() {
            s.recording.directory = dir;
        }
        let dir = s.multicorder.directory.clone();
        s.multicorder = self.multicorder.clone();
        if !self.multicorder.directory.exists() {
            s.multicorder.directory = dir;
        }
        s.external = self.external.clone();
        s.overlays.channels = self.overlay_channels;
        s.audio.loudness_standard = self.loudness_standard;
        s.audio.custom_target = self.loudness_target;
        s.audio.loudness_mode = self.loudness_mode;
        s.vertical = self.vertical.clone();
        s.categories = self.categories.clone();
        if let Some(bg) = &self.vertical.background
            && !bg.exists()
        {
            notes.push(format!(
                "Saída vertical: a imagem de fundo {} não existe neste computador.",
                bg.display()
            ));
        }
        notes
    }
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            version: PRESET_VERSION,
            inputs: Vec::new(),
            preview: None,
            program: None,
            playlists: Vec::new(),
            playlist_selected: 0,
            playlist: PresetPlaylist::default(),
            project: None,
            automation: None,
        }
    }
}

/// Uma entrada do preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetInput {
    /// Nome mostrado (o operador pode ter renomeado).
    pub title: String,
    pub source: PresetSource,
    pub looping: bool,
    pub volume: f32,
    pub muted: bool,
    /// Áudio automático (só toca no ar).
    pub follow_video: bool,
    /// Usa o áudio da entrada nesta posição (câmera + microfone).
    pub audio_from: Option<usize>,
    /// Caixa recolhida na lista.
    pub collapsed: bool,
    /// Mark In / Mark Out em segundos (vídeo e áudio).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark_in: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark_out: Option<f64>,
    /// Categoria (0–5: vermelho, verde, laranja, roxo, ciano, azul).
    #[serde(rename = "categoria", skip_serializing_if = "Option::is_none")]
    pub category: Option<u8>,
    /// Configurações da entrada: cor, chroma/luma key e posição.
    #[serde(rename = "imagem", skip_serializing_if = "InputLook::is_neutral")]
    pub look: InputLook,
    /// Ganho de entrada (dB) e canais (aba Áudio).
    #[serde(rename = "ganho_db", skip_serializing_if = "is_zero")]
    pub gain_db: f32,
    #[serde(rename = "canais", skip_serializing_if = "is_stereo")]
    pub channels: ChannelMode,
    /// Título com o som das entradas das camadas Entrada do modelo.
    #[serde(rename = "som_das_camadas", skip_serializing_if = "is_false")]
    pub layers_audio: bool,
    /// O que o clique na caixa da entrada faz.
    #[serde(rename = "clique", skip_serializing_if = "is_preview")]
    pub click: ClickAction,
}

fn is_preview(c: &ClickAction) -> bool {
    *c == ClickAction::Preview
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn is_stereo(m: &ChannelMode) -> bool {
    *m == ChannelMode::Estereo
}

impl Default for PresetInput {
    fn default() -> Self {
        Self {
            title: String::new(),
            source: PresetSource::default(),
            looping: false,
            volume: 1.0,
            muted: false,
            follow_video: true,
            audio_from: None,
            collapsed: false,
            mark_in: None,
            mark_out: None,
            category: None,
            look: InputLook::default(),
            gain_db: 0.0,
            channels: ChannelMode::Estereo,
            layers_audio: false,
            click: ClickAction::Preview,
        }
    }
}

/// De onde vem uma entrada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum PresetSource {
    /// Vídeo, imagem ou áudio do disco.
    Arquivo { path: PathBuf },
    /// Entrada ao vivo (câmera, Blackmagic, NDI, stream, microfone, gerador).
    AoVivo {
        #[serde(default)]
        video: Option<PresetVideo>,
        #[serde(default)]
        audio: PresetAudio,
    },
    /// Título feito com um modelo do Composer.
    Titulo {
        model: u32,
        #[serde(default)]
        texts: BTreeMap<String, String>,
        #[serde(default)]
        bindings: BTreeMap<String, FieldBinding>,
    },
}

impl Default for PresetSource {
    fn default() -> Self {
        Self::Arquivo {
            path: PathBuf::new(),
        }
    }
}

/// Vídeo de uma entrada ao vivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum PresetVideo {
    /// Câmera, placa Blackmagic ou fonte NDI da lista de dispositivos. `key`
    /// identifica o aparelho; `name` serve para achá-lo se a chave mudar.
    Dispositivo {
        key: String,
        name: String,
        #[serde(default)]
        ndi: bool,
        /// Blackmagic: formato do sinal (vazio = automático).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        modo: String,
        /// Blackmagic: conexão (vazio = automática).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        conexao: String,
        /// Câmera: tamanho, fps e formato escolhidos (sem a tabela = automático).
        #[serde(default, skip_serializing_if = "CameraSetting::is_auto")]
        captura: CameraSetting,
        /// NDI: qualidade da recepção (sem a chave = alta).
        #[serde(default, skip_serializing_if = "NdiQuality::is_default")]
        qualidade_ndi: NdiQuality,
    },
    Barras,
    Stream {
        url: String,
    },
    /// Fonte NDI digitada pelo nome e/ou endereço.
    Ndi {
        name: String,
        address: String,
        /// Qualidade da recepção (sem a chave = alta).
        #[serde(default, skip_serializing_if = "NdiQuality::is_default")]
        qualidade: NdiQuality,
    },
    /// Tela do computador.
    Tela {
        monitor: u32,
        #[serde(default)]
        cursor: bool,
    },
    /// Página da web (navegador embutido). Largura/altura 0 = tamanho do projeto.
    Navegador {
        url: String,
        #[serde(default)]
        largura: u32,
        #[serde(default)]
        altura: u32,
        #[serde(default)]
        transparente: bool,
    },
}

/// Áudio próprio de uma entrada ao vivo.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum PresetAudio {
    #[default]
    Nenhum,
    /// Junto com o vídeo (SDI/HDMI, NDI, stream).
    Embutido,
    Dispositivo {
        key: String,
        name: String,
    },
    Tom,
}

/// Uma PlayList salva.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetPlaylist {
    pub name: String,
    pub items: Vec<PresetPlaylistItem>,
    pub looping: bool,
    pub clear_overlays: bool,
    pub manual: bool,
}

/// Um item da PlayList, pela posição da entrada.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PresetPlaylistItem {
    pub input: usize,
    pub duration_secs: f32,
    pub transition: TransitionConfig,
    pub from_start: bool,
}

impl Preset {
    /// Lê um preset do disco.
    pub fn load(path: &Path) -> CoreResult<Self> {
        let text = fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_owned(),
            source,
        })?;
        let mut preset: Self = toml::from_str(&text).map_err(|e| CoreError::InvalidSettings {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        preset.normalize();
        Ok(preset)
    }

    /// Grava de forma atômica (arquivo temporário + renomear).
    pub fn save(&self, path: &Path) -> CoreResult<()> {
        let io_err = |source| CoreError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(io_err)?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| CoreError::InvalidSettings {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        let tmp = path.with_extension(format!("{PRESET_EXTENSION}.tmp"));
        fs::write(&tmp, text).map_err(io_err)?;
        fs::rename(&tmp, path).map_err(io_err)?;
        Ok(())
    }

    /// Descarta referências a posições que não existem (arquivo editado à mão).
    pub fn normalize(&mut self) {
        let n = self.inputs.len();
        let valid = |i: &Option<usize>| i.filter(|i| *i < n);
        self.preview = valid(&self.preview);
        self.program = valid(&self.program);
        for (i, input) in self.inputs.iter_mut().enumerate() {
            input.audio_from = valid(&input.audio_from).filter(|from| *from != i);
            input.volume = input.volume.clamp(0.0, 2.0);
        }
        // Sem encadear: quem dá o áudio não pode usar o de outra entrada.
        let sources: Vec<bool> = (0..n)
            .map(|i| self.inputs.iter().any(|x| x.audio_from == Some(i)))
            .collect();
        for (i, input) in self.inputs.iter_mut().enumerate() {
            if sources[i] {
                input.audio_from = None;
            }
        }
        // Arquivo antigo, com uma PlayList só.
        let legacy = std::mem::take(&mut self.playlist);
        if self.playlists.is_empty() && legacy != PresetPlaylist::default() {
            self.playlists.push(PresetPlaylist {
                name: if legacy.name.trim().is_empty() {
                    "PlayList 1".into()
                } else {
                    legacy.name.clone()
                },
                ..legacy
            });
        }
        for (i, list) in self.playlists.iter_mut().enumerate() {
            list.items.retain(|it| it.input < n);
            if list.name.trim().is_empty() {
                list.name = format!("PlayList {}", i + 1);
            }
        }
        self.playlist_selected = self
            .playlist_selected
            .min(self.playlists.len().saturating_sub(1));
    }
}

/// Caminho de um arquivo do preset que sumiu: procura o mesmo nome na pasta do
/// preset (preset e VTs copiados juntos para outro computador ou pendrive).
pub fn find_moved_file(original: &Path, preset_path: &Path) -> Option<PathBuf> {
    if original.exists() {
        return Some(original.to_owned());
    }
    let name = original.file_name()?;
    let candidate = preset_path.parent()?.join(name);
    candidate.exists().then_some(candidate)
}

/// Pasta padrão dos presets: Documentos/Sintonia Stream/Presets.
pub fn default_dir() -> Option<PathBuf> {
    directories::UserDirs::new()
        .and_then(|d| d.document_dir().map(Path::to_path_buf))
        .map(|d| d.join("Sintonia Stream").join("Presets"))
}

/// Nome do preset para mostrar ("Culto de domingo" de ".../Culto de domingo.sintonia").
pub fn preset_name(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transition::TransitionKind;

    fn sample() -> Preset {
        let mut texts = BTreeMap::new();
        texts.insert("nome".into(), "Maria Silva".into());
        Preset {
            inputs: vec![
                PresetInput {
                    title: "Câmera 1 - Palco".into(),
                    source: PresetSource::AoVivo {
                        video: Some(PresetVideo::Dispositivo {
                            key: "GstMFDevice|Logitech C920|0".into(),
                            name: "Logitech C920".into(),
                            ndi: false,
                            modo: String::new(),
                            conexao: String::new(),
                            captura: CameraSetting::exactly(&crate::camera::CameraMode {
                                width: 1280,
                                height: 720,
                                fps_num: 30,
                                fps_den: 1,
                                codec: crate::camera::CameraCodec::Mjpeg,
                            }),
                            qualidade_ndi: NdiQuality::Alta,
                        }),
                        audio: PresetAudio::Nenhum,
                    },
                    audio_from: Some(2),
                    ..PresetInput::default()
                },
                PresetInput {
                    title: "Vinheta".into(),
                    source: PresetSource::Arquivo {
                        path: PathBuf::from("/videos/vinheta.mp4"),
                    },
                    looping: true,
                    volume: 0.8,
                    mark_in: Some(2.5),
                    mark_out: Some(30.0),
                    category: Some(2),
                    ..PresetInput::default()
                },
                PresetInput {
                    title: "Microfone".into(),
                    source: PresetSource::AoVivo {
                        video: None,
                        audio: PresetAudio::Dispositivo {
                            key: "GstWasapi2Device|Microfone (USB)|0".into(),
                            name: "Microfone (USB)".into(),
                        },
                    },
                    follow_video: false,
                    ..PresetInput::default()
                },
                PresetInput {
                    title: "Terço inferior".into(),
                    source: PresetSource::Titulo {
                        model: 1,
                        texts,
                        bindings: BTreeMap::new(),
                    },
                    ..PresetInput::default()
                },
            ],
            preview: Some(1),
            program: Some(0),
            playlists: vec![
                PresetPlaylist {
                    name: "Abertura".into(),
                    items: vec![PresetPlaylistItem {
                        input: 1,
                        duration_secs: 0.0,
                        transition: TransitionConfig::new(TransitionKind::Fade, 500),
                        from_start: true,
                    }],
                    looping: true,
                    ..PresetPlaylist::default()
                },
                PresetPlaylist {
                    name: "Intervalo".into(),
                    ..PresetPlaylist::default()
                },
            ],
            playlist_selected: 1,
            ..Preset::default()
        }
    }

    #[test]
    fn saves_and_loads_the_same_production() {
        let dir = std::env::temp_dir().join(format!("sintonia-preset-{}", std::process::id()));
        let path = dir.join("Culto de domingo.sintonia");
        let preset = sample();
        preset.save(&path).expect("salvar");
        let text = fs::read_to_string(&path).expect("ler");
        assert!(text.contains("tipo = \"ao_vivo\""), "{text}");
        assert!(text.contains("Maria Silva"), "{text}");
        let back = Preset::load(&path).expect("abrir");
        assert_eq!(back, preset);
        assert_eq!(preset_name(&path), "Culto de domingo");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ndi_quality_is_kept_only_when_low() {
        let low = PresetVideo::Ndi {
            name: "ESTUDIO (Câmera 2)".into(),
            address: String::new(),
            qualidade: NdiQuality::Baixa,
        };
        let text = toml::to_string(&low).expect("salva");
        assert!(text.contains("qualidade = \"baixa\""), "{text}");
        assert_eq!(toml::from_str::<PresetVideo>(&text).expect("lê"), low);
        // Preset antigo (sem a chave): qualidade alta.
        let old: PresetVideo =
            toml::from_str("tipo = \"ndi\"\nname = \"A\"\naddress = \"\"\n").expect("antigo");
        assert_eq!(
            old,
            PresetVideo::Ndi {
                name: "A".into(),
                address: String::new(),
                qualidade: NdiQuality::Alta,
            }
        );
        let high = toml::to_string(&old).expect("salva");
        assert!(!high.contains("qualidade"), "{high}");
    }

    #[test]
    fn normalize_drops_broken_references_and_chains() {
        let mut p = sample();
        p.preview = Some(9);
        p.inputs[1].audio_from = Some(1); // ela mesma
        p.inputs[2].audio_from = Some(1); // o microfone é fonte da câmera 1: sem encadear
        p.playlists[0].items[0].input = 7;
        p.playlist_selected = 5;
        p.normalize();
        assert_eq!(p.preview, None);
        assert_eq!(p.program, Some(0));
        assert_eq!(p.inputs[0].audio_from, Some(2));
        assert_eq!(p.inputs[1].audio_from, None);
        assert_eq!(p.inputs[2].audio_from, None);
        assert!(p.playlists[0].items.is_empty());
        assert_eq!(p.playlist_selected, 1);
    }

    #[test]
    fn old_single_playlist_file_still_opens() {
        let text = r#"
version = 1

[[inputs]]
title = "VT"
[inputs.source]
tipo = "arquivo"
path = "/vt.mp4"

[playlist]
looping = true
[[playlist.items]]
input = 0
duration_secs = 5.0
from_start = true
[playlist.items.transition]
kind = "Cut"
duration_ms = 0
"#;
        let mut p: Preset = toml::from_str(text).expect("ler");
        p.normalize();
        assert_eq!(p.playlists.len(), 1);
        assert_eq!(p.playlists[0].name, "PlayList 1");
        assert!(p.playlists[0].looping);
        assert_eq!(p.playlists[0].items.len(), 1);
        // E não volta a gravar o campo antigo.
        let out = toml::to_string_pretty(&p).expect("toml");
        assert!(!out.contains("[playlist]"), "{out}");
    }

    #[test]
    fn project_goes_in_the_preset_without_the_stream_key() {
        let mut current = Settings::default();
        current.stream.destinations[0].url = "rtmp://a.rtmp.youtube.com/live2".into();
        current.stream.destinations[0].stream_key = "CHAVE-SECRETA".into();
        current.stream.destinations[0].enabled = true;
        current.stream.destinations[1].url = "rtmp://live.twitch.tv/app".into();
        current.stream.destinations[1].stream_key = "OUTRA".into();
        current.video = VideoFormat::new(1920, 1080, 60, 1);
        current.ftb_duration_ms = 1500;
        let project = PresetProject::from_settings(&current);
        let text = toml::to_string_pretty(&Preset {
            project: Some(project.clone()),
            ..Preset::default()
        })
        .expect("toml");
        assert!(
            !text.contains("CHAVE-SECRETA") && !text.contains("OUTRA"),
            "{text}"
        );
        assert!(text.contains("[projeto"), "{text}");

        // Outro dia, outras configurações: abrir o preset volta o projeto e
        // reaproveita a chave salva para o mesmo servidor (mesmo noutra posição).
        let mut today = Settings::default();
        today.stream.destinations[3].url = "rtmp://a.rtmp.youtube.com/live2".into();
        today.stream.destinations[3].stream_key = "CHAVE-SECRETA".into();
        let notes = project.apply_to(&mut today);
        assert_eq!(today.video, VideoFormat::new(1920, 1080, 60, 1));
        assert_eq!(today.ftb_duration_ms, 1500);
        assert_eq!(today.stream.destinations[0].stream_key, "CHAVE-SECRETA");
        assert!(today.stream.destinations[0].enabled);
        // Twitch não estava ligado e não tinha chave aqui: fica vazio, sem aviso.
        assert_eq!(today.stream.destinations[1].stream_key, "");
        assert!(notes.is_empty(), "{notes:?}");
        // Destino ligado sem chave: avisa.
        let mut empty = Settings::default();
        let notes = project.apply_to(&mut empty);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("destino 1"), "{notes:?}");
    }

    #[test]
    fn moved_file_is_found_next_to_the_preset() {
        let dir = std::env::temp_dir().join(format!("sintonia-preset-mv-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("pasta");
        let vt = dir.join("vt.mp4");
        fs::write(&vt, b"x").expect("vt");
        let preset_path = dir.join("p.sintonia");
        let gone = Path::new("/nao/existe/vt.mp4");
        assert_eq!(find_moved_file(gone, &preset_path), Some(vt.clone()));
        assert_eq!(find_moved_file(&vt, &preset_path), Some(vt));
        assert_eq!(
            find_moved_file(Path::new("/nao/existe/outro.mp4"), &preset_path),
            None
        );
        let _ = fs::remove_dir_all(dir);
    }
}
