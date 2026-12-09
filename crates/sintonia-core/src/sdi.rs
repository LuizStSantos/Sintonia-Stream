//! Saídas SDI/HDMI das placas Blackmagic DeckLink: os formatos que as placas
//! aceitam (do SD ao 4K DCI) e a configuração de cada saída — uma por conector
//! (DeckLink Duo/Quad: várias ao mesmo tempo, cada uma com formato e fonte).

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::format::VideoFormat;
use crate::overlay::OVERLAY_CHANNELS;

/// Um grupo de resolução (o 1º campo do formato na tela).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SdiResolution {
    /// Como aparece na lista ("Full HD 1080p").
    pub label: &'static str,
    /// Curto, para etiquetas ("1080p").
    pub short: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Resoluções na ordem da lista (as mais usadas primeiro).
pub const SDI_RESOLUTIONS: [SdiResolution; 10] = [
    SdiResolution {
        label: "Full HD 1080p (1920×1080)",
        short: "1080p",
        width: 1920,
        height: 1080,
    },
    SdiResolution {
        label: "Full HD 1080i (1920×1080, entrelaçado)",
        short: "1080i",
        width: 1920,
        height: 1080,
    },
    SdiResolution {
        label: "HD 720p (1280×720)",
        short: "720p",
        width: 1280,
        height: 720,
    },
    SdiResolution {
        label: "4K UHD (3840×2160)",
        short: "4K UHD",
        width: 3840,
        height: 2160,
    },
    SdiResolution {
        label: "4K DCI (4096×2160, cinema)",
        short: "4K DCI",
        width: 4096,
        height: 2160,
    },
    SdiResolution {
        label: "2K DCI (2048×1080, cinema)",
        short: "2K DCI",
        width: 2048,
        height: 1080,
    },
    SdiResolution {
        label: "SD 480i 4:3 (NTSC / PAL-M)",
        short: "480i 4:3",
        width: 720,
        height: 486,
    },
    SdiResolution {
        label: "SD 480i 16:9 (NTSC / PAL-M)",
        short: "480i 16:9",
        width: 720,
        height: 486,
    },
    SdiResolution {
        label: "SD 576i 4:3 (PAL)",
        short: "576i 4:3",
        width: 720,
        height: 576,
    },
    SdiResolution {
        label: "SD 576i 16:9 (PAL)",
        short: "576i 16:9",
        width: 720,
        height: 576,
    },
];

/// Um formato de saída das placas (o `id` é o nome do modo no GStreamer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SdiMode {
    pub id: &'static str,
    /// Índice em [`SDI_RESOLUTIONS`].
    pub resolution: usize,
    /// Cadência como aparece ("29,97"); nos entrelaçados, a de campos.
    pub rate: &'static str,
    pub width: u32,
    pub height: u32,
    /// Quadros (não campos) por segundo.
    pub fps_num: u32,
    pub fps_den: u32,
    pub interlaced: bool,
    /// Campo de cima primeiro (todos os entrelaçados, menos o NTSC).
    pub top_field_first: bool,
    /// Proporção do pixel (SD não tem pixel quadrado).
    pub par: (u32, u32),
}

impl SdiMode {
    /// "1080p 29,97", "4K UHD 60", "1080i 59,94".
    pub fn label(&self) -> String {
        let res = SDI_RESOLUTIONS.get(self.resolution).map_or("", |r| r.short);
        format!("{res} {}", self.rate)
    }

    /// Cadência para a lista ("29,97 quadros/s", "59,94i (29,97 quadros/s)").
    pub fn rate_label(&self) -> String {
        if self.interlaced {
            let frames = f64::from(self.fps_num) / f64::from(self.fps_den.max(1));
            let frames = format!("{frames:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .replace('.', ",");
            format!("{}i ({frames} quadros/s)", self.rate)
        } else {
            format!("{} quadros/s", self.rate)
        }
    }

    /// Quadros por segundo como número (entrelaçado: quadros, não campos).
    pub fn fps(&self) -> f64 {
        f64::from(self.fps_num) / f64::from(self.fps_den.max(1))
    }
}

/// Cadências progressivas: sufixo do nome, rótulo e fração.
const PROGRESSIVE: [(&str, &str, u32, u32); 8] = [
    ("2398", "23,98", 24_000, 1001),
    ("24", "24", 24, 1),
    ("25", "25", 25, 1),
    ("2997", "29,97", 30_000, 1001),
    ("30", "30", 30, 1),
    ("50", "50", 50, 1),
    ("5994", "59,94", 60_000, 1001),
    ("60", "60", 60, 1),
];

/// Formatos progressivos de uma resolução (`rates` = índices em `PROGRESSIVE`).
fn push_progressive(list: &mut Vec<SdiMode>, res: usize, prefix: &str, rates: &[usize]) {
    let r = SDI_RESOLUTIONS[res];
    for &i in rates {
        let (suffix, rate, num, den) = PROGRESSIVE[i];
        list.push(SdiMode {
            // Montado uma vez só (tabela estática do processo).
            id: Box::leak(format!("{prefix}{suffix}").into_boxed_str()),
            resolution: res,
            rate,
            width: r.width,
            height: r.height,
            fps_num: num,
            fps_den: den,
            interlaced: false,
            top_field_first: false,
            par: (1, 1),
        });
    }
}

/// Formatos entrelaçados: (nome, resolução, rótulo, quadros/s, campo de cima
/// primeiro, proporção do pixel).
type Interlaced = (
    &'static str,
    usize,
    &'static str,
    (u32, u32),
    bool,
    (u32, u32),
);

const INTERLACED_HD: [Interlaced; 3] = [
    ("1080i50", 1, "50", (25, 1), true, (1, 1)),
    ("1080i5994", 1, "59,94", (30_000, 1001), true, (1, 1)),
    ("1080i60", 1, "60", (30, 1), true, (1, 1)),
];

/// SD: o NTSC (e o PAL-M) começa pelo campo de baixo.
const INTERLACED_SD: [Interlaced; 4] = [
    ("ntsc", 6, "59,94", (30_000, 1001), false, (10, 11)),
    (
        "ntsc-widescreen",
        7,
        "59,94",
        (30_000, 1001),
        false,
        (40, 33),
    ),
    ("pal", 8, "50", (25, 1), true, (12, 11)),
    ("pal-widescreen", 9, "50", (25, 1), true, (16, 11)),
];

fn push_interlaced(list: &mut Vec<SdiMode>, modes: &[Interlaced]) {
    for &(id, res, rate, (num, den), tff, par) in modes {
        let r = SDI_RESOLUTIONS[res];
        list.push(SdiMode {
            id,
            resolution: res,
            rate,
            width: r.width,
            height: r.height,
            fps_num: num,
            fps_den: den,
            interlaced: true,
            top_field_first: tff,
            par,
        });
    }
}

/// Todos os formatos, agrupados na ordem de [`SDI_RESOLUTIONS`].
pub fn sdi_modes() -> &'static [SdiMode] {
    static MODES: OnceLock<Vec<SdiMode>> = OnceLock::new();
    MODES.get_or_init(|| {
        let all: Vec<usize> = (0..PROGRESSIVE.len()).collect();
        let mut list = Vec::new();
        push_progressive(&mut list, 0, "1080p", &all);
        push_interlaced(&mut list, &INTERLACED_HD);
        push_progressive(&mut list, 2, "720p", &[5, 6, 7]);
        push_progressive(&mut list, 3, "2160p", &all);
        push_progressive(&mut list, 4, "4kdcip", &all);
        push_progressive(&mut list, 5, "2kdcip", &all);
        push_interlaced(&mut list, &INTERLACED_SD);
        list
    })
}

/// Formato pelo nome (`None` se não existe).
pub fn sdi_mode(id: &str) -> Option<&'static SdiMode> {
    sdi_modes().iter().find(|m| m.id == id)
}

/// Formatos de uma resolução, na ordem da cadência.
pub fn sdi_modes_of(resolution: usize) -> impl Iterator<Item = &'static SdiMode> {
    sdi_modes()
        .iter()
        .filter(move |m| m.resolution == resolution)
}

/// Formato que combina com o projeto: mesma resolução (4K, 2K DCI, 720p) e
/// mesma cadência. O que não existe em SDI (720p30, 1440p…) sai em 1080p na
/// mesma cadência.
pub fn sdi_mode_for(format: &VideoFormat) -> &'static str {
    let fps = f64::from(format.fps_num) / f64::from(format.fps_den.max(1));
    let rate = PROGRESSIVE
        .iter()
        .find(|(_, _, num, den)| (f64::from(*num) / f64::from(*den) - fps).abs() < 0.01)
        .map_or("30", |(suffix, ..)| *suffix);
    let prefix = if format.height >= 2160 && format.width >= 4096 {
        "4kdcip"
    } else if format.height >= 2160 {
        "2160p"
    } else if format.width == 2048 && format.height == 1080 {
        "2kdcip"
    } else if format.height == 720 && matches!(rate, "50" | "5994" | "60") {
        "720p"
    } else {
        "1080p"
    };
    sdi_mode(&format!("{prefix}{rate}")).map_or("1080p30", |m| m.id)
}

/// De onde vem a imagem de uma saída externa (SDI ou NDI).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExternalSource {
    /// O Output (com as camadas de overlay marcadas).
    #[default]
    Output,
    /// Uma entrada crua (sem transições nem overlays), como no MultiCorder.
    Entrada,
}

/// Uma saída SDI/HDMI (um conector da placa).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SdiOutput {
    pub enabled: bool,
    /// Nome dado pelo operador ("Telão", "Retorno do palco"); vazio = o da placa.
    pub name: String,
    /// Número da saída no GStreamer (0 = a primeira); vale quando a placa não
    /// tem identificação permanente.
    pub device: u32,
    /// Identificação permanente do conector (`persistent-id`), -1 = sem.
    pub persistent_id: i64,
    /// Nome da placa como o sistema mostra ("DeckLink Duo (2)").
    pub device_name: String,
    /// Formato (`auto` = o do projeto, ou ex.: `1080i5994`, `2160p30`).
    pub mode: String,
    /// 10 bits (v210) em vez de 8.
    pub ten_bit: bool,
    pub source: ExternalSource,
    /// Entrada mostrada quando `source` = Entrada (pelo nome).
    pub input: String,
    pub overlays: [bool; OVERLAY_CHANNELS],
}

impl Default for SdiOutput {
    fn default() -> Self {
        Self {
            enabled: false,
            name: String::new(),
            device: 0,
            persistent_id: -1,
            device_name: String::new(),
            mode: "auto".into(),
            ten_bit: false,
            source: ExternalSource::Output,
            input: String::new(),
            overlays: [true; OVERLAY_CHANNELS],
        }
    }
}

impl SdiOutput {
    /// Nome para mostrar: o dado pelo operador, senão o da placa, senão
    /// "Saída N".
    pub fn title(&self) -> String {
        if !self.name.trim().is_empty() {
            self.name.trim().to_owned()
        } else if !self.device_name.is_empty() {
            self.device_name.clone()
        } else {
            format!("Saída {}", self.device + 1)
        }
    }

    /// Formato que vai ser usado (resolve o `auto` pelo projeto).
    pub fn resolved_mode(&self, project: &VideoFormat) -> &'static SdiMode {
        let id = if self.mode.trim().is_empty() || self.mode == "auto" {
            sdi_mode_for(project)
        } else {
            self.mode.as_str()
        };
        sdi_mode(id)
            .or_else(|| sdi_mode(sdi_mode_for(project)))
            .unwrap_or(&sdi_modes()[4])
    }

    /// As duas apontam para o mesmo conector?
    pub fn same_connector(&self, other: &Self) -> bool {
        if self.persistent_id >= 0 && other.persistent_id >= 0 {
            self.persistent_id == other.persistent_id
        } else {
            self.device == other.device && self.device_name == other.device_name
        }
    }
}

/// Uma saída de placa Blackmagic achada no computador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SdiDevice {
    /// Nome como o sistema mostra ("DeckLink Duo (2)").
    pub name: String,
    /// `persistent-id` do conector, se a placa tiver.
    pub persistent_id: Option<i64>,
    /// Posição na lista (vira o `device-number` quando não há `persistent-id`).
    pub number: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_resolution_has_modes_and_ids_are_unique() {
        for (i, res) in SDI_RESOLUTIONS.iter().enumerate() {
            assert!(sdi_modes_of(i).count() > 0, "{}", res.label);
        }
        let mut ids: Vec<&str> = sdi_modes().iter().map(|m| m.id).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
        // Agrupados na ordem da lista de resoluções.
        let order: Vec<usize> = sdi_modes().iter().map(|m| m.resolution).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn project_picks_the_matching_mode() {
        let f = |w, h, n, d| sdi_mode_for(&VideoFormat::new(w, h, n, d));
        assert_eq!(f(1920, 1080, 30, 1), "1080p30");
        assert_eq!(f(1920, 1080, 30_000, 1001), "1080p2997");
        assert_eq!(f(1280, 720, 30, 1), "1080p30");
        assert_eq!(f(1280, 720, 60, 1), "720p60");
        assert_eq!(f(3840, 2160, 60, 1), "2160p60");
        // 4K em 25 e 29,97 continua 4K (antes caía para 1080p).
        assert_eq!(f(3840, 2160, 25, 1), "2160p25");
        assert_eq!(f(3840, 2160, 30_000, 1001), "2160p2997");
        assert_eq!(f(2560, 1440, 30, 1), "1080p30");
        assert_eq!(f(1080, 1920, 30, 1), "1080p30");
    }

    #[test]
    fn geometry_and_labels() {
        let m = sdi_mode("1080i5994").expect("1080i");
        assert_eq!(
            (m.width, m.height, m.fps_num, m.fps_den),
            (1920, 1080, 30_000, 1001)
        );
        assert!(m.interlaced && m.top_field_first);
        assert_eq!(m.label(), "1080i 59,94");
        assert_eq!(m.rate_label(), "59,94i (29,97 quadros/s)");
        let m = sdi_mode("2160p30").expect("4K");
        assert_eq!((m.width, m.height), (3840, 2160));
        assert_eq!(m.label(), "4K UHD 30");
        let ntsc = sdi_mode("ntsc").expect("ntsc");
        assert!(!ntsc.top_field_first);
        assert_eq!(ntsc.par, (10, 11));
        assert_eq!(sdi_mode("4kdcip24").map(|m| m.width), Some(4096));
    }

    #[test]
    fn output_resolves_auto_and_unknown_modes() {
        let project = VideoFormat::new(3840, 2160, 25, 1);
        let mut out = SdiOutput::default();
        assert_eq!(out.resolved_mode(&project).id, "2160p25");
        out.mode = "720p50".into();
        assert_eq!(out.resolved_mode(&project).id, "720p50");
        out.mode = "8kp30".into();
        assert_eq!(out.resolved_mode(&project).id, "2160p25");
        assert_eq!(out.title(), "Saída 1");
        out.device_name = "DeckLink Duo (2)".into();
        assert_eq!(out.title(), "DeckLink Duo (2)");
        out.name = " Telão ".into();
        assert_eq!(out.title(), "Telão");
    }
}
