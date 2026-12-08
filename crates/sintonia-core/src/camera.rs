//! Formato de captura de câmeras (USB, virtuais, placas de captura genéricas):
//! tamanho, quadros por segundo e codificação.
//!
//! A câmera anuncia o que sabe entregar ([`CameraMode`]s, lidos pela
//! `sintonia-media`); o operador escolhe ([`CameraSetting`], cada parte pode
//! ficar no automático) e [`resolve`] decide o modo de verdade. Sem escolha
//! nenhuma, o automático pega o maior tamanho até o do projeto com fps que
//! alcance o do projeto, preferindo vídeo cru e depois MJPEG. Isso evita o
//! clássico "webcam em 1080p a 5 fps" (vídeo cru numa USB 2), quando ela daria
//! 30 fps em MJPEG.

use serde::{Deserialize, Serialize};

use crate::format::VideoFormat;

/// Como a câmera manda as imagens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraCodec {
    /// Vídeo cru (YUY2, NV12…): sem decodificar, mas pesado para o cabo USB.
    #[serde(rename = "cru")]
    Raw,
    /// MJPEG: comprimido pela câmera; o jeito usual de ter 1080p a 30 fps na USB.
    Mjpeg,
    /// H.264 comprimido pela própria câmera (algumas Logitech e câmeras IP/USB).
    H264,
}

impl CameraCodec {
    pub const ALL: [Self; 3] = [Self::Raw, Self::Mjpeg, Self::H264];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Raw => "Cru (sem compressão)",
            Self::Mjpeg => "MJPEG",
            Self::H264 => "H.264",
        }
    }

    pub const fn short(self) -> &'static str {
        match self {
            Self::Raw => "cru",
            Self::Mjpeg => "MJPEG",
            Self::H264 => "H.264",
        }
    }

    /// Preferência do automático (menor = melhor): cru não decodifica nada;
    /// MJPEG é leve de decodificar; H.264 por último.
    const fn rank(self) -> u8 {
        match self {
            Self::Raw => 0,
            Self::Mjpeg => 1,
            Self::H264 => 2,
        }
    }
}

/// Um modo que a câmera sabe entregar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CameraMode {
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub codec: CameraCodec,
}

impl CameraMode {
    pub fn fps(&self) -> f64 {
        f64::from(self.fps_num) / f64::from(self.fps_den.max(1))
    }

    /// "1920×1080 · 30 fps · MJPEG".
    pub fn label(&self) -> String {
        format!(
            "{} · {} · {}",
            size_label(self.width, self.height),
            fps_label(self.fps_num, self.fps_den),
            self.codec.short()
        )
    }

    fn same_fps(&self, num: u32, den: u32) -> bool {
        (self.fps() - f64::from(num) / f64::from(den.max(1))).abs() < 0.01
    }
}

/// "1920×1080".
pub fn size_label(width: u32, height: u32) -> String {
    format!("{width}×{height}")
}

/// "30 fps", "29,97 fps", "7,5 fps".
pub fn fps_label(num: u32, den: u32) -> String {
    let fps = f64::from(num) / f64::from(den.max(1));
    let text = if (fps - fps.round()).abs() < 0.005 {
        format!("{}", fps.round())
    } else {
        format!("{fps:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .replace('.', ",")
    };
    format!("{text} fps")
}

/// O que o operador escolheu. Zero / `None` = automático naquela parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CameraSetting {
    #[serde(default, rename = "largura")]
    pub width: u32,
    #[serde(default, rename = "altura")]
    pub height: u32,
    #[serde(default)]
    pub fps_num: u32,
    #[serde(default = "um", skip_serializing_if = "is_one")]
    pub fps_den: u32,
    #[serde(default, rename = "formato", skip_serializing_if = "Option::is_none")]
    pub codec: Option<CameraCodec>,
}

fn um() -> u32 {
    1
}

#[allow(clippy::trivially_copy_pass_by_ref)] // assinatura exigida pelo serde
fn is_one(v: &u32) -> bool {
    *v == 1
}

impl Default for CameraSetting {
    fn default() -> Self {
        Self::AUTO
    }
}

impl CameraSetting {
    /// Tudo no automático.
    pub const AUTO: Self = Self {
        width: 0,
        height: 0,
        fps_num: 0,
        fps_den: 1,
        codec: None,
    };

    pub fn is_auto(&self) -> bool {
        self.width == 0 && self.height == 0 && self.fps_num == 0 && self.codec.is_none()
    }

    /// Fixa exatamente este modo.
    pub fn exactly(mode: &CameraMode) -> Self {
        Self {
            width: mode.width,
            height: mode.height,
            fps_num: mode.fps_num,
            fps_den: mode.fps_den,
            codec: Some(mode.codec),
        }
    }

    fn accepts(&self, m: &CameraMode) -> bool {
        (self.width == 0 || (m.width == self.width && m.height == self.height))
            && (self.fps_num == 0 || m.same_fps(self.fps_num, self.fps_den))
            && self.codec.is_none_or(|c| c == m.codec)
    }

    /// "Automático" ou o que foi fixado ("1280×720 · 30 fps · automático").
    pub fn label(&self) -> String {
        if self.is_auto() {
            return "Automático".into();
        }
        let size = if self.width == 0 {
            "tamanho automático".to_owned()
        } else {
            size_label(self.width, self.height)
        };
        let fps = if self.fps_num == 0 {
            "fps automático".to_owned()
        } else {
            fps_label(self.fps_num, self.fps_den)
        };
        let codec = self.codec.map_or("formato automático", CameraCodec::short);
        format!("{size} · {fps} · {codec}")
    }
}

/// O modo a usar: o melhor entre os que a câmera anuncia e que batem com o
/// que foi escolhido. `None` se a câmera não anunciou nada (aí ela abre como
/// o sistema decidir) ou se nada bate com a escolha.
///
/// Preferência do automático, nesta ordem:
/// 1. fps que alcança o do projeto (29,97 conta como 30);
/// 2. mesma proporção do projeto (16:9 num projeto 16:9);
/// 3. o maior tamanho que cabe no projeto (se nenhum cabe, o menor acima);
/// 4. vídeo cru, depois MJPEG, depois H.264;
/// 5. o fps mais perto do projeto (sem capturar 60 para usar 30).
pub fn resolve(
    modes: &[CameraMode],
    wanted: &CameraSetting,
    project: &VideoFormat,
) -> Option<CameraMode> {
    let alvo_fps = project.fps();
    let (pw, ph) = (project.width.max(1), project.height.max(1));
    let proj_ratio = f64::from(pw) / f64::from(ph);
    // Projeto em pé: compara pelo lado maior e pela área.
    let (maior, area) = (pw.max(ph), u64::from(pw) * u64::from(ph));
    modes
        .iter()
        .filter(|m| m.width > 0 && m.height > 0 && wanted.accepts(m))
        .min_by_key(|m| {
            let alcanca = m.fps() + 0.05 >= alvo_fps;
            let ratio = f64::from(m.width) / f64::from(m.height);
            let mesma_proporcao = (ratio - proj_ratio).abs() < 0.02;
            let m_area = u64::from(m.width) * u64::from(m.height);
            let cabe = m.width.max(m.height) <= maior && m_area <= area;
            // Cabe: maior primeiro. Não cabe: menor primeiro, depois dos que cabem.
            let tamanho = if cabe {
                (0u8, u64::MAX - m_area)
            } else {
                (1u8, m_area)
            };
            let distancia_fps = if alcanca {
                ((m.fps() - alvo_fps) * 1000.0).round() as i64
            } else {
                ((alvo_fps - m.fps()) * 1000.0).round() as i64
            };
            (
                !alcanca,
                !mesma_proporcao,
                tamanho,
                m.codec.rank(),
                distancia_fps,
            )
        })
        .copied()
}

/// Tamanhos que a câmera oferece, do maior para o menor.
pub fn sizes(modes: &[CameraMode]) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = modes.iter().map(|m| (m.width, m.height)).collect();
    v.sort_by_key(|&(w, h)| std::cmp::Reverse((u64::from(w) * u64::from(h), w)));
    v.dedup();
    v
}

/// Quadros por segundo oferecidos num tamanho (0 = qualquer), do maior para o menor.
pub fn rates(modes: &[CameraMode], width: u32, height: u32) -> Vec<(u32, u32)> {
    let mut v: Vec<(u32, u32)> = modes
        .iter()
        .filter(|m| width == 0 || (m.width == width && m.height == height))
        .map(|m| (m.fps_num, m.fps_den))
        .collect();
    v.sort_by(|a, b| {
        let fa = f64::from(a.0) / f64::from(a.1.max(1));
        let fb = f64::from(b.0) / f64::from(b.1.max(1));
        fb.total_cmp(&fa)
    });
    v.dedup_by(|a, b| {
        (f64::from(a.0) / f64::from(a.1.max(1)) - f64::from(b.0) / f64::from(b.1.max(1))).abs()
            < 0.01
    });
    v
}

/// Codificações oferecidas num tamanho e fps (0 = qualquer).
pub fn codecs(modes: &[CameraMode], width: u32, height: u32, fps: (u32, u32)) -> Vec<CameraCodec> {
    let mut v: Vec<CameraCodec> = modes
        .iter()
        .filter(|m| width == 0 || (m.width == width && m.height == height))
        .filter(|m| fps.0 == 0 || m.same_fps(fps.0, fps.1))
        .map(|m| m.codec)
        .collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(width: u32, height: u32, fps: u32, codec: CameraCodec) -> CameraMode {
        CameraMode {
            width,
            height,
            fps_num: fps,
            fps_den: 1,
            codec,
        }
    }

    /// Uma webcam USB 2 típica (C920): cru só em baixa resolução a 30 fps.
    fn webcam() -> Vec<CameraMode> {
        use CameraCodec::*;
        vec![
            m(1920, 1080, 5, Raw),
            m(1280, 720, 10, Raw),
            m(640, 480, 30, Raw),
            m(640, 360, 30, Raw),
            m(1920, 1080, 30, Mjpeg),
            m(1920, 1080, 24, Mjpeg),
            m(1280, 720, 30, Mjpeg),
            m(1280, 720, 60, Mjpeg),
            m(1920, 1080, 30, H264),
        ]
    }

    #[test]
    fn automatic_avoids_the_slow_raw_mode_and_picks_full_hd_mjpeg() {
        let got = resolve(&webcam(), &CameraSetting::AUTO, &VideoFormat::FHD_1080P30);
        assert_eq!(got, Some(m(1920, 1080, 30, CameraCodec::Mjpeg)));
        // 29,97 conta como 30.
        let got = resolve(&webcam(), &CameraSetting::AUTO, &VideoFormat::FHD_1080P2997);
        assert_eq!(got, Some(m(1920, 1080, 30, CameraCodec::Mjpeg)));
    }

    #[test]
    fn automatic_fits_the_project_and_does_not_capture_more_fps_than_needed() {
        let got = resolve(&webcam(), &CameraSetting::AUTO, &VideoFormat::HD_720P30);
        assert_eq!(got, Some(m(1280, 720, 30, CameraCodec::Mjpeg)));
        let got = resolve(&webcam(), &CameraSetting::AUTO, &VideoFormat::HD_720P60);
        assert_eq!(got, Some(m(1280, 720, 60, CameraCodec::Mjpeg)));
        // Projeto 4K: a maior que a câmera tem.
        let got = resolve(&webcam(), &CameraSetting::AUTO, &VideoFormat::UHD_2160P30);
        assert_eq!(got, Some(m(1920, 1080, 30, CameraCodec::Mjpeg)));
    }

    #[test]
    fn raw_wins_when_it_reaches_the_same_size_and_fps() {
        let mut modes = webcam();
        modes.push(m(1280, 720, 30, CameraCodec::Raw));
        let got = resolve(&modes, &CameraSetting::AUTO, &VideoFormat::HD_720P30);
        assert_eq!(got, Some(m(1280, 720, 30, CameraCodec::Raw)));
    }

    #[test]
    fn partial_choice_fills_the_rest_automatically() {
        let only_720 = CameraSetting {
            width: 1280,
            height: 720,
            ..CameraSetting::AUTO
        };
        let got = resolve(&webcam(), &only_720, &VideoFormat::FHD_1080P30);
        assert_eq!(got, Some(m(1280, 720, 30, CameraCodec::Mjpeg)));
        let raw = CameraSetting {
            codec: Some(CameraCodec::Raw),
            ..CameraSetting::AUTO
        };
        let got = resolve(&webcam(), &raw, &VideoFormat::FHD_1080P30);
        assert_eq!(
            got,
            Some(m(640, 360, 30, CameraCodec::Raw)),
            "16:9 antes de 4:3"
        );
        let exact = CameraSetting::exactly(&m(1920, 1080, 24, CameraCodec::Mjpeg));
        assert_eq!(
            resolve(&webcam(), &exact, &VideoFormat::FHD_1080P30),
            Some(m(1920, 1080, 24, CameraCodec::Mjpeg))
        );
        let impossible = CameraSetting::exactly(&m(3840, 2160, 30, CameraCodec::Mjpeg));
        assert_eq!(
            resolve(&webcam(), &impossible, &VideoFormat::FHD_1080P30),
            None
        );
        assert_eq!(
            resolve(&[], &CameraSetting::AUTO, &VideoFormat::FHD_1080P30),
            None
        );
    }

    #[test]
    fn vertical_project_still_gets_full_hd() {
        let got = resolve(
            &webcam(),
            &CameraSetting::AUTO,
            &VideoFormat::VERTICAL_1080X1920_30,
        );
        assert_eq!(got, Some(m(1920, 1080, 30, CameraCodec::Mjpeg)));
    }

    #[test]
    fn options_for_the_menus() {
        let w = webcam();
        assert_eq!(sizes(&w)[0], (1920, 1080));
        assert_eq!(sizes(&w).len(), 4);
        assert_eq!(rates(&w, 1920, 1080), vec![(30, 1), (24, 1), (5, 1)]);
        assert_eq!(rates(&w, 0, 0)[0], (60, 1));
        assert_eq!(
            codecs(&w, 1920, 1080, (30, 1)),
            vec![CameraCodec::Mjpeg, CameraCodec::H264]
        );
        assert_eq!(codecs(&w, 0, 0, (0, 1)).len(), 3);
    }

    #[test]
    fn labels_in_portuguese() {
        assert_eq!(
            m(1920, 1080, 30, CameraCodec::Mjpeg).label(),
            "1920×1080 · 30 fps · MJPEG"
        );
        assert_eq!(fps_label(30000, 1001), "29,97 fps");
        assert_eq!(fps_label(15, 2), "7,5 fps");
        assert_eq!(CameraSetting::AUTO.label(), "Automático");
        let s = CameraSetting {
            width: 1280,
            height: 720,
            ..CameraSetting::AUTO
        };
        assert_eq!(s.label(), "1280×720 · fps automático · formato automático");
    }

    #[test]
    fn setting_round_trips_in_toml_and_auto_is_default() {
        let s = CameraSetting::exactly(&m(1280, 720, 60, CameraCodec::Mjpeg));
        let text = toml::to_string(&s).expect("toml");
        assert!(
            text.contains("largura = 1280") && text.contains("formato = \"mjpeg\""),
            "{text}"
        );
        let back: CameraSetting = toml::from_str(&text).expect("ler");
        assert_eq!(back, s);
        let empty: CameraSetting = toml::from_str("").expect("vazio");
        assert!(empty.is_auto());
        assert_eq!(empty, CameraSetting::AUTO);
    }
}
