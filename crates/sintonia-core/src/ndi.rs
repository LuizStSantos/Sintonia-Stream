//! NDI: as saídas da Externa (várias ao mesmo tempo, cada uma com nome na
//! rede, fonte e qualidade) e a qualidade com que uma entrada NDI é recebida.

use serde::{Deserialize, Serialize};

use crate::format::VideoFormat;
use crate::overlay::OVERLAY_CHANNELS;
use crate::sdi::ExternalSource;

/// Alturas oferecidas para uma saída NDI (a largura segue a proporção do
/// projeto). Só as menores que o projeto aparecem na lista.
pub const NDI_HEIGHTS: [u32; 5] = [2160, 1080, 720, 540, 360];

/// Cadências de uma saída NDI: (id, rótulo, numerador, denominador).
pub const NDI_RATES: [(&str, &str, u32, u32); 9] = [
    ("60", "60", 60, 1),
    ("5994", "59,94", 60_000, 1001),
    ("50", "50", 50, 1),
    ("30", "30", 30, 1),
    ("2997", "29,97", 30_000, 1001),
    ("25", "25", 25, 1),
    ("24", "24", 24, 1),
    ("15", "15", 15, 1),
    ("10", "10", 10, 1),
];

/// Quantas saídas NDI dá para criar.
pub const MAX_NDI_OUTPUTS: usize = 8;

/// "29,97", "30", "59,94".
pub fn fps_label(num: u32, den: u32) -> String {
    let fps = f64::from(num) / f64::from(den.max(1));
    if (fps - fps.round()).abs() < 0.001 {
        format!("{}", fps.round() as u32)
    } else {
        format!("{fps:.2}").replace('.', ",")
    }
}

/// Uma saída NDI (um nome na rede).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NdiOutput {
    pub enabled: bool,
    /// Nome que aparece na rede ("Sintonia Stream", "Retorno do palco").
    pub name: String,
    pub source: ExternalSource,
    /// Entrada mostrada quando `source` = Entrada (pelo nome).
    pub input: String,
    pub overlays: [bool; OVERLAY_CHANNELS],
    /// Altura da imagem (0 = a do projeto); a largura segue a proporção.
    pub height: u32,
    /// Quadros por segundo: `auto` = os do projeto, ou um id de [`NDI_RATES`].
    pub fps: String,
}

impl Default for NdiOutput {
    fn default() -> Self {
        Self {
            enabled: false,
            name: String::new(),
            source: ExternalSource::Output,
            input: String::new(),
            overlays: [true; OVERLAY_CHANNELS],
            height: 0,
            fps: "auto".into(),
        }
    }
}

impl NdiOutput {
    /// A saída de sempre: "Sintonia Stream", ligada, com o Output.
    pub fn main() -> Self {
        Self {
            enabled: true,
            name: "Sintonia Stream".into(),
            ..Default::default()
        }
    }

    /// Nome na rede (sem espaços nas pontas).
    pub fn title(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            "NDI".into()
        } else {
            name.to_owned()
        }
    }

    /// Tamanho que sai (nunca maior que o projeto; largura par).
    pub fn size(&self, project: &VideoFormat) -> (u32, u32) {
        if self.height == 0 || self.height >= project.height {
            return (project.width, project.height);
        }
        let h = self.height & !1;
        let w = (u64::from(project.width) * u64::from(h) / u64::from(project.height.max(1))) as u32;
        ((w + 1) & !1, h)
    }

    /// Quadros por segundo que saem (num, den).
    pub fn rate(&self, project: &VideoFormat) -> (u32, u32) {
        NDI_RATES
            .iter()
            .find(|(id, ..)| *id == self.fps)
            .map_or((project.fps_num, project.fps_den), |(_, _, n, d)| (*n, *d))
    }

    /// Igual ao projeto (sem escala nem troca de cadência)?
    pub fn is_full(&self, project: &VideoFormat) -> bool {
        self.size(project) == (project.width, project.height)
            && self.rate(project) == (project.fps_num, project.fps_den)
    }

    /// "1280×720 · 30" — o que sai de fato.
    pub fn quality_label(&self, project: &VideoFormat) -> String {
        let (w, h) = self.size(project);
        let (n, d) = self.rate(project);
        format!("{w}×{h} · {}", fps_label(n, d))
    }

    /// Mesmo nome na rede (os outros programas não distinguiriam)?
    pub fn same_name(&self, other: &Self) -> bool {
        self.title().to_lowercase() == other.title().to_lowercase()
    }
}

/// Com que qualidade uma entrada NDI é recebida (como o "Low Bandwidth" do
/// vMix): a baixa pede ao transmissor a versão de prévia, bem mais leve na rede.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NdiQuality {
    #[default]
    Alta,
    Baixa,
}

impl NdiQuality {
    pub const ALL: [Self; 2] = [Self::Alta, Self::Baixa];

    pub fn label(self) -> &'static str {
        match self {
            Self::Alta => "Alta (imagem completa)",
            Self::Baixa => "Baixa (prévia, economiza a rede)",
        }
    }

    /// Valor do `bandwidth` do `ndisrc` (número do NDI SDK: 100 = a maior,
    /// 0 = a menor).
    pub fn bandwidth(self) -> i32 {
        match self {
            Self::Alta => 100,
            Self::Baixa => 0,
        }
    }

    /// O mesmo, para versões do plugin em que a opção é uma lista de nomes.
    pub fn bandwidth_nick(self) -> &'static str {
        match self {
            Self::Alta => "highest",
            Self::Baixa => "lowest",
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::Alta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_follows_the_project_and_never_grows() {
        let fhd = VideoFormat::new(1920, 1080, 30_000, 1001);
        let mut out = NdiOutput::main();
        assert_eq!(out.size(&fhd), (1920, 1080));
        assert!(out.is_full(&fhd));
        assert_eq!(out.quality_label(&fhd), "1920×1080 · 29,97");
        out.height = 720;
        assert_eq!(out.size(&fhd), (1280, 720));
        out.height = 540;
        assert_eq!(out.size(&fhd), (960, 540));
        out.height = 2160;
        assert_eq!(out.size(&fhd), (1920, 1080));
        // Projeto em pé: a largura segue a proporção (e fica par).
        let vertical = VideoFormat::new(1080, 1920, 30, 1);
        out.height = 720;
        assert_eq!(out.size(&vertical), (406, 720));
        out.fps = "15".into();
        assert_eq!(out.rate(&fhd), (15, 1));
        assert!(!out.is_full(&fhd));
        out.fps = "outra".into();
        assert_eq!(out.rate(&fhd), (30_000, 1001));
    }

    #[test]
    fn names_and_labels() {
        assert_eq!(fps_label(60_000, 1001), "59,94");
        assert_eq!(fps_label(25, 1), "25");
        let a = NdiOutput {
            name: " Retorno ".into(),
            ..Default::default()
        };
        let b = NdiOutput {
            name: "retorno".into(),
            ..Default::default()
        };
        assert!(a.same_name(&b));
        assert_eq!(a.title(), "Retorno");
        assert_eq!(NdiOutput::default().title(), "NDI");
        assert_eq!(NdiQuality::Baixa.bandwidth(), 0);
        assert_eq!(NdiQuality::Alta.bandwidth(), 100);
    }
}
