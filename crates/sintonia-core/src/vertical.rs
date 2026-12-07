//! Saída vertical 9:16 (Instagram, TikTok, YouTube Shorts, Kwai): um 2º Output
//! em pé, feito automaticamente do mesmo Output 16:9, transmitido e gravado
//! junto. O desenho de cada modelo fica no `sintonia-mixer` (`vertical`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::VideoFormat;
use crate::overlay::OVERLAY_CHANNELS;

/// Como o quadro deitado vira em pé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalModel {
    /// Corta o meio (dá para mover o recorte para os lados).
    Recorte,
    /// Imagem inteira; o fundo é o próprio vídeo ampliado e borrado.
    /// (O antigo "Esticar", que deformava a imagem, abre como este.)
    #[default]
    #[serde(alias = "esticar")]
    FundoDesfocado,
    /// Imagem inteira sobre uma arte (imagem ou cor) do operador.
    FundoDaMarca,
}

impl VerticalModel {
    pub const ALL: [Self; 3] = [Self::Recorte, Self::FundoDesfocado, Self::FundoDaMarca];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Recorte => "Recorte",
            Self::FundoDesfocado => "Fundo desfocado",
            Self::FundoDaMarca => "Fundo da marca",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::Recorte => "corta o meio; dá para mover o recorte",
            Self::FundoDesfocado => "imagem inteira; fundo é o próprio vídeo borrado",
            Self::FundoDaMarca => "imagem inteira sobre uma arte sua",
        }
    }

    /// Pelo nome, sem diferenciar maiúsculas e espaços nas pontas.
    pub fn from_name(name: &str) -> Option<Self> {
        let wanted = name.trim().to_lowercase();
        Self::ALL
            .into_iter()
            .find(|m| m.label().to_lowercase() == wanted)
    }

    /// O vídeo aparece inteiro numa faixa (os modelos com fundo).
    pub const fn has_band(self) -> bool {
        matches!(self, Self::FundoDesfocado | Self::FundoDaMarca)
    }
}

/// Onde fica a faixa com o vídeo inteiro (modelos com fundo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerticalPosition {
    EmCima,
    #[default]
    NoMeio,
    Embaixo,
}

impl VerticalPosition {
    pub const ALL: [Self; 3] = [Self::EmCima, Self::NoMeio, Self::Embaixo];

    pub const fn label(self) -> &'static str {
        match self {
            Self::EmCima => "Em cima",
            Self::NoMeio => "No meio",
            Self::Embaixo => "Embaixo",
        }
    }

    /// Fração do espaço livre que fica acima da faixa.
    pub const fn fraction(self) -> f32 {
        match self {
            Self::EmCima => 0.2,
            Self::NoMeio => 0.5,
            Self::Embaixo => 0.8,
        }
    }
}

/// Configurações da saída vertical.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VerticalSettings {
    /// Saída vertical ligada (monitor, prévia, destinos e gravação verticais).
    pub enabled: bool,
    pub model: VerticalModel,
    /// Desfoque do fundo, 0–100 (Fundo desfocado).
    pub blur: u8,
    /// Escurecer o fundo, 0–100 (Fundo desfocado e Fundo da marca).
    pub darken: u8,
    /// Onde fica a faixa com o vídeo (Fundo desfocado e Fundo da marca).
    pub position: VerticalPosition,
    /// Recorte: 0 = encostado à esquerda, 50 = meio, 100 = encostado à direita.
    pub crop_center: u8,
    /// Fundo da marca: imagem (o ideal é 1080×1920). Sem imagem, a cor.
    pub background: Option<PathBuf>,
    /// Fundo da marca sem imagem (RGB).
    pub background_color: [u8; 3],
    /// Camadas de overlay 1–4 que aparecem na vertical.
    pub overlays: [bool; OVERLAY_CHANNELS],
    /// Gravar também a vertical (2º arquivo, "… vertical.mp4").
    pub record: bool,
    /// Mostrar o monitor vertical ao lado do Output.
    pub monitor: bool,
}

impl Default for VerticalSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            model: VerticalModel::default(),
            blur: 70,
            darken: 30,
            position: VerticalPosition::default(),
            crop_center: 50,
            background: None,
            background_color: [0x6B, 0x12, 0x12],
            overlays: [true; OVERLAY_CHANNELS],
            record: false,
            monitor: true,
        }
    }
}

impl VerticalSettings {
    /// Máscara das camadas (bit 0 = camada 1), como na gravação limpa.
    pub fn overlay_mask(&self) -> u8 {
        self.overlays
            .iter()
            .enumerate()
            .filter(|(_, on)| **on)
            .fold(0u8, |m, (i, _)| m | (1 << i))
    }

    /// Resumo curto: "Fundo desfocado · 1080×1920".
    pub fn describe(&self, project: &VideoFormat) -> String {
        let f = vertical_format(project);
        format!("{} · {}×{}", self.model.label(), f.width, f.height)
    }
}

/// Formato da vertical para um projeto: em pé, com o lado menor igual à altura
/// do projeto (1920×1080 → 1080×1920; 1280×720 → 720×1280).
pub fn vertical_format(project: &VideoFormat) -> VideoFormat {
    let short = project.width.min(project.height).max(2);
    let w = short - short % 2;
    let h = ((f64::from(w) * 16.0 / 9.0 / 2.0).round() as u32 * 2).max(2);
    VideoFormat::new(w, h, project.fps_num, project.fps_den)
}

/// Formato de um destino de transmissão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamFormat {
    /// Horizontal 16:9 (YouTube, Facebook, site).
    #[default]
    Horizontal,
    /// Vertical 9:16 (Instagram, TikTok, Shorts).
    Vertical,
}

impl StreamFormat {
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Horizontal => "16:9",
            Self::Vertical => "9:16",
        }
    }

    pub const fn is_vertical(self) -> bool {
        matches!(self, Self::Vertical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_size_follows_the_project() {
        let f = vertical_format(&VideoFormat::new(1920, 1080, 30, 1));
        assert_eq!((f.width, f.height, f.fps_num), (1080, 1920, 30));
        let f = vertical_format(&VideoFormat::new(1280, 720, 60000, 1001));
        assert_eq!(
            (f.width, f.height, f.fps_num, f.fps_den),
            (720, 1280, 60000, 1001)
        );
    }

    #[test]
    fn mask_and_names() {
        let mut v = VerticalSettings::default();
        assert_eq!(v.overlay_mask(), 0b1111);
        v.overlays[1] = false;
        assert_eq!(v.overlay_mask(), 0b1101);
        assert_eq!(
            VerticalModel::from_name(" fundo DESFOCADO "),
            Some(VerticalModel::FundoDesfocado)
        );
        assert_eq!(
            VerticalModel::from_name("Fundo da marca"),
            Some(VerticalModel::FundoDaMarca)
        );
        assert_eq!(VerticalModel::from_name("outro"), None);
        assert_eq!(
            v.describe(&VideoFormat::new(1920, 1080, 30, 1)),
            "Fundo desfocado · 1080×1920"
        );
    }

    #[test]
    fn old_stretch_model_opens_as_blurred_background() {
        let v: VerticalSettings = toml::from_str("model = \"esticar\"").expect("ler");
        assert_eq!(v.model, VerticalModel::FundoDesfocado);
    }

    #[test]
    fn old_settings_without_vertical_still_load() {
        let v: VerticalSettings = toml::from_str("enabled = true").expect("ler");
        assert!(v.enabled);
        assert_eq!(v.model, VerticalModel::FundoDesfocado);
        assert_eq!(v.blur, 70);
    }
}
