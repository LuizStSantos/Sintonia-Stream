//! Ajustes de imagem de cada entrada (como as *Input Settings* do vMix): cor,
//! chroma/luma key e posição (zoom, mover, girar, recortar, espelhar).
//!
//! Valores relativos (frações do quadro), para valerem igual no quadro do
//! mixer e na miniatura. O desenho (a referência, no processador) fica em
//! [`draw`]; a placa de vídeo faz a mesma conta.

pub mod draw;

use serde::{Deserialize, Serialize};

/// Tudo o que muda a imagem de uma entrada.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct InputLook {
    #[serde(rename = "cor")]
    pub colour: ColourAdjust,
    #[serde(rename = "key")]
    pub key: KeySettings,
    #[serde(rename = "posicao")]
    pub position: Position,
}

impl InputLook {
    /// Nada mudado: o quadro passa direto, sem custo.
    pub fn is_neutral(&self) -> bool {
        self.colour.is_neutral()
            && self.key.mode == KeyMode::Desligado
            && self.position.is_neutral()
    }

    /// Com os valores dentro dos limites (ex.: vindos de um preset editado à mão).
    pub fn clamped(mut self) -> Self {
        self.colour = self.colour.clamped();
        self.key = self.key.clamped();
        self.position = self.position.clamped();
        self
    }
}

/// Aba **Cor**: brilho, contraste, gama, saturação, ganho de cada canal e
/// opacidade.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColourAdjust {
    /// −1 a 1 (0 = igual).
    #[serde(rename = "brilho")]
    pub brightness: f32,
    /// 0 a 2 (1 = igual).
    #[serde(rename = "contraste")]
    pub contrast: f32,
    /// 0,2 a 3 (1 = igual; maior clareia os meios-tons).
    #[serde(rename = "gama")]
    pub gamma: f32,
    /// 0 a 2 (0 = preto e branco, 1 = igual).
    #[serde(rename = "saturacao")]
    pub saturation: f32,
    /// Ganho de cada canal, 0 a 2 (1 = igual).
    #[serde(rename = "vermelho")]
    pub red: f32,
    #[serde(rename = "verde")]
    pub green: f32,
    #[serde(rename = "azul")]
    pub blue: f32,
    /// 0 a 1 (1 = opaco).
    #[serde(rename = "opacidade")]
    pub opacity: f32,
}

impl Default for ColourAdjust {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            opacity: 1.0,
        }
    }
}

impl ColourAdjust {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    pub fn clamped(self) -> Self {
        Self {
            brightness: fin(self.brightness, 0.0).clamp(-1.0, 1.0),
            contrast: fin(self.contrast, 1.0).clamp(0.0, 2.0),
            gamma: fin(self.gamma, 1.0).clamp(0.2, 3.0),
            saturation: fin(self.saturation, 1.0).clamp(0.0, 2.0),
            red: fin(self.red, 1.0).clamp(0.0, 2.0),
            green: fin(self.green, 1.0).clamp(0.0, 2.0),
            blue: fin(self.blue, 1.0).clamp(0.0, 2.0),
            opacity: fin(self.opacity, 1.0).clamp(0.0, 1.0),
        }
    }
}

/// Tipo de recorte por cor/brilho.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMode {
    #[default]
    Desligado,
    /// Tira uma cor (fundo verde ou azul).
    Chroma,
    /// Tira o que é escuro (ex.: letras brancas sobre preto).
    Luma,
}

impl KeyMode {
    pub const ALL: [Self; 3] = [Self::Desligado, Self::Chroma, Self::Luma];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Desligado => "Desligado",
            Self::Chroma => "Chroma key",
            Self::Luma => "Luma key",
        }
    }
}

/// Aba **Chroma key**.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeySettings {
    #[serde(rename = "modo")]
    pub mode: KeyMode,
    /// Cor que some (RGB).
    #[serde(rename = "cor")]
    pub color: [u8; 3],
    /// 0 a 1: quanto a cor do pixel pode se afastar da cor-chave e ainda sumir.
    #[serde(rename = "tolerancia")]
    pub tolerance: f32,
    /// 0 a 1: largura da borda meio transparente.
    #[serde(rename = "suavidade")]
    pub softness: f32,
    /// 0 a 1: tira o reflexo da cor-chave (cabelo e bordas esverdeados).
    #[serde(rename = "reflexo")]
    pub spill: f32,
    /// Luma: abaixo deste brilho (0 a 1) some.
    #[serde(rename = "limiar")]
    pub luma_threshold: f32,
    /// Luma: suavidade da passagem (0 a 1).
    #[serde(rename = "suavidade_luma")]
    pub luma_softness: f32,
}

impl Default for KeySettings {
    fn default() -> Self {
        Self {
            mode: KeyMode::Desligado,
            color: Self::GREEN,
            tolerance: 0.45,
            softness: 0.15,
            spill: 0.5,
            luma_threshold: 0.1,
            luma_softness: 0.1,
        }
    }
}

impl KeySettings {
    /// Verde de fundo de chroma.
    pub const GREEN: [u8; 3] = [0x00, 0xB1, 0x40];
    /// Azul de fundo de chroma.
    pub const BLUE: [u8; 3] = [0x00, 0x47, 0xBB];

    pub fn clamped(self) -> Self {
        Self {
            mode: self.mode,
            color: self.color,
            tolerance: fin(self.tolerance, 0.45).clamp(0.0, 1.0),
            softness: fin(self.softness, 0.15).clamp(0.0, 1.0),
            spill: fin(self.spill, 0.5).clamp(0.0, 1.0),
            luma_threshold: fin(self.luma_threshold, 0.1).clamp(0.0, 1.0),
            luma_softness: fin(self.luma_softness, 0.1).clamp(0.0, 1.0),
        }
    }
}

/// Aba **Posição**: zoom, mover, girar, recortar e espelhar.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Position {
    /// 0,05 a 5 (1 = tamanho do quadro).
    pub zoom: f32,
    /// Deslocamento do centro em frações do quadro (−1 a 1; 0,5 = meio quadro
    /// para a direita/para baixo).
    #[serde(rename = "mover_x")]
    pub pan_x: f32,
    #[serde(rename = "mover_y")]
    pub pan_y: f32,
    /// Graus, sentido horário (−180 a 180).
    #[serde(rename = "girar")]
    pub rotate: f32,
    /// Recorte de cada lado, fração da imagem (0 a 1): esquerda, direita, cima, baixo.
    #[serde(rename = "recorte")]
    pub crop: [f32; 4],
    /// Espelhar na horizontal.
    #[serde(rename = "espelhar")]
    pub mirror: bool,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            rotate: 0.0,
            crop: [0.0; 4],
            mirror: false,
        }
    }
}

impl Position {
    pub fn is_neutral(&self) -> bool {
        *self == Self::default()
    }

    /// Só recorte/espelho (sem zoom, mover nem girar): cópia direta, sem filtro.
    pub fn is_identity_geometry(&self) -> bool {
        self.zoom == 1.0 && self.pan_x == 0.0 && self.pan_y == 0.0 && self.rotate == 0.0
    }

    pub fn clamped(self) -> Self {
        let mut crop = self.crop.map(|c| fin(c, 0.0).clamp(0.0, 1.0));
        // Esquerda + direita (e cima + baixo) nunca somem com a imagem inteira.
        for (a, b) in [(0, 1), (2, 3)] {
            let sum = crop[a] + crop[b];
            if sum > 0.98 {
                crop[a] *= 0.98 / sum;
                crop[b] *= 0.98 / sum;
            }
        }
        let rotate = fin(self.rotate, 0.0);
        Self {
            zoom: fin(self.zoom, 1.0).clamp(0.05, 5.0),
            pan_x: fin(self.pan_x, 0.0).clamp(-1.0, 1.0),
            pan_y: fin(self.pan_y, 0.0).clamp(-1.0, 1.0),
            rotate: ((rotate + 180.0).rem_euclid(360.0) - 180.0).clamp(-180.0, 180.0),
            crop,
            mirror: self.mirror,
        }
    }

    /// Imagem pequena num canto (picture-in-picture): `corner` 0 = em cima à
    /// esquerda, 1 = em cima à direita, 2 = embaixo à esquerda, 3 = embaixo à direita.
    pub fn picture_in_picture(corner: u8) -> Self {
        let zoom = 0.33;
        let margin = 0.04;
        let off = 0.5 - zoom / 2.0 - margin;
        let (sx, sy) = match corner % 4 {
            0 => (-1.0, -1.0),
            1 => (1.0, -1.0),
            2 => (-1.0, 1.0),
            _ => (1.0, 1.0),
        };
        Self {
            zoom,
            pan_x: sx * off,
            pan_y: sy * off,
            ..Self::default()
        }
    }
}

/// Valor finito ou o padrão (NaN/infinito num preset editado à mão).
fn fin(v: f32, default: f32) -> f32 {
    if v.is_finite() { v } else { default }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_neutral() {
        assert!(InputLook::default().is_neutral());
        let mut look = InputLook::default();
        look.position.mirror = true;
        assert!(!look.is_neutral());
        let mut look = InputLook::default();
        look.key.mode = KeyMode::Chroma;
        assert!(!look.is_neutral());
    }

    #[test]
    fn clamped_keeps_values_sane() {
        let mut look = InputLook::default();
        look.colour.contrast = 9.0;
        look.colour.opacity = f32::NAN;
        look.position.zoom = 0.0;
        look.position.rotate = 270.0;
        look.position.crop = [0.7, 0.7, 0.0, 0.0];
        let c = look.clamped();
        assert_eq!(c.colour.contrast, 2.0);
        assert_eq!(c.colour.opacity, 1.0);
        assert_eq!(c.position.zoom, 0.05);
        assert!((c.position.rotate + 90.0).abs() < 1e-4);
        assert!(c.position.crop[0] + c.position.crop[1] <= 0.981);
    }

    #[test]
    fn picture_in_picture_stays_inside() {
        for corner in 0..4 {
            let p = Position::picture_in_picture(corner);
            let half = p.zoom / 2.0;
            assert!(p.pan_x.abs() + half <= 0.5 && p.pan_y.abs() + half <= 0.5);
        }
    }

    #[test]
    fn toml_uses_portuguese_names() {
        let mut look = InputLook::default();
        look.colour.brightness = 0.2;
        look.key.mode = KeyMode::Chroma;
        let text = toml::to_string(&look).expect("toml");
        assert!(text.contains("brilho = 0.2"), "{text}");
        assert!(text.contains("modo = \"chroma\""), "{text}");
        let back: InputLook = toml::from_str(&text).expect("ler");
        assert_eq!(back, look);
        // Campos que faltam ficam no padrão.
        let partial: InputLook = toml::from_str("[posicao]\nzoom = 0.5").expect("ler");
        assert_eq!(partial.position.zoom, 0.5);
        assert!(partial.colour.is_neutral());
    }
}
