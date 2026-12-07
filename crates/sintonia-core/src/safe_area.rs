//! Áreas seguras (como no vMix): guias sobre o Preview/Output para não pôr
//! texto ou logo onde a TV corta, grades para compor a imagem e o modelo da
//! vertical — o que do quadro deitado aparece no 9:16 e onde os botões e
//! textos das redes sociais cobrem a imagem.
//!
//! Tudo em frações do quadro (0–1), para valer em qualquer resolução.

use serde::{Deserialize, Serialize};

use crate::VideoFormat;
use crate::vertical::{VerticalModel, VerticalSettings, vertical_format};

/// Guia mostrada sobre o monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeAreaMode {
    #[default]
    Desligada,
    /// EBU R95 / SMPTE ST 2046-1: ação 93%, títulos 90%.
    EbuSmpte,
    /// Clássica da TV: ação 90%, títulos 80%.
    Classica,
    /// Regra dos terços (3×3).
    Tercos,
    /// Grade 4×4.
    Grade4,
    /// Grade 8×8.
    Grade8,
}

impl SafeAreaMode {
    pub const ALL: [Self; 6] = [
        Self::Desligada,
        Self::EbuSmpte,
        Self::Classica,
        Self::Tercos,
        Self::Grade4,
        Self::Grade8,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Desligada => "Desligada",
            Self::EbuSmpte => "EBU/SMPTE (93% · 90%)",
            Self::Classica => "Clássica (90% · 80%)",
            Self::Tercos => "Terços (3×3)",
            Self::Grade4 => "Grade 4×4",
            Self::Grade8 => "Grade 8×8",
        }
    }

    pub const fn hint(self) -> &'static str {
        match self {
            Self::Desligada => "sem guia",
            Self::EbuSmpte => "padrão atual da TV: ação 93%, títulos 90%",
            Self::Classica => "TV antiga: ação 90%, títulos 80%",
            Self::Tercos => "para enquadrar pessoas e objetos",
            Self::Grade4 | Self::Grade8 => "para alinhar elementos",
        }
    }

    /// Frações (área de ação, área de títulos) do quadro.
    pub const fn areas(self) -> Option<(f32, f32)> {
        match self {
            Self::EbuSmpte => Some((0.93, 0.90)),
            Self::Classica => Some((0.90, 0.80)),
            _ => None,
        }
    }

    /// Divisões da grade (3 = terços).
    pub const fn grid(self) -> Option<u32> {
        match self {
            Self::Tercos => Some(3),
            Self::Grade4 => Some(4),
            Self::Grade8 => Some(8),
            _ => None,
        }
    }
}

/// Preferências das áreas seguras (ficam nas configurações da interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafeAreaSettings {
    pub mode: SafeAreaMode,
    /// Mostrar também no Output (como no vMix, o padrão é só no Preview).
    pub on_output: bool,
    /// Mostrar no Preview/Output o que entra na vertical 9:16.
    pub vertical_guide: bool,
    /// Marcar onde os botões e textos das redes sociais cobrem a vertical.
    pub social_zones: bool,
}

impl Default for SafeAreaSettings {
    fn default() -> Self {
        Self {
            mode: SafeAreaMode::Desligada,
            on_output: false,
            vertical_guide: false,
            social_zones: true,
        }
    }
}

impl SafeAreaSettings {
    /// Alguma guia aparece sobre os monitores deitados?
    pub fn any(&self) -> bool {
        self.mode != SafeAreaMode::Desligada || self.vertical_guide
    }
}

/// Retângulo em frações do quadro (0–1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FrameRect {
    pub const WHOLE: Self = Self::new(0.0, 0.0, 1.0, 1.0);

    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Centralizado, com `fraction` da largura e da altura.
    pub fn centered(fraction: f32) -> Self {
        let m = (1.0 - fraction) / 2.0;
        Self::new(m, m, fraction, fraction)
    }

    /// Parte em comum (`None` se não se tocam).
    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.w).min(other.x + other.w);
        let y1 = (self.y + self.h).min(other.y + other.h);
        (x1 - x0 > 1e-4 && y1 - y0 > 1e-4).then(|| Self::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// Leva `self` (em frações de `from`) para as frações de `to`.
    fn remap(&self, from: &Self, to: &Self) -> Self {
        let sx = to.w / from.w.max(1e-6);
        let sy = to.h / from.h.max(1e-6);
        Self::new(
            to.x + (self.x - from.x) * sx,
            to.y + (self.y - from.y) * sy,
            self.w * sx,
            self.h * sy,
        )
    }
}

/// Como o quadro deitado aparece na vertical: a parte `visible` do quadro
/// deitado é desenhada em `placed` no quadro em pé (igual ao mixer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VerticalMapping {
    pub visible: FrameRect,
    pub placed: FrameRect,
}

impl VerticalMapping {
    /// Para o projeto e o modelo da vertical escolhidos.
    pub fn new(project: &VideoFormat, look: &VerticalSettings) -> Self {
        let out = vertical_format(project);
        let (sw, sh) = (project.width.max(1) as f32, project.height.max(1) as f32);
        let (vw, vh) = (out.width.max(1) as f32, out.height.max(1) as f32);
        match look.model {
            VerticalModel::Recorte => {
                // Mesma conta do `crop_area` do mixer.
                let target = vw / vh;
                let t = f32::from(look.crop_center.min(100)) / 100.0;
                let visible = if sw / sh > target {
                    let cw = sh * target / sw;
                    FrameRect::new((1.0 - cw) * t, 0.0, cw, 1.0)
                } else {
                    let ch = sw / target / sh;
                    FrameRect::new(0.0, (1.0 - ch) * t, 1.0, ch)
                };
                Self {
                    visible,
                    placed: FrameRect::WHOLE,
                }
            }
            VerticalModel::FundoDesfocado | VerticalModel::FundoDaMarca => {
                // Mesma conta da `band` do mixer: largura toda, na posição.
                let bh = (vw * sh / sw).round().clamp(1.0, vh);
                let y0 = ((vh - bh) * look.position.fraction()).round();
                Self {
                    visible: FrameRect::WHOLE,
                    placed: FrameRect::new(0.0, y0 / vh, 1.0, bh / vh),
                }
            }
        }
    }

    /// Um retângulo do quadro em pé, levado para o quadro deitado (só a parte
    /// que vem do vídeo; o fundo dos modelos com faixa fica de fora).
    pub fn to_source(&self, vertical: &FrameRect) -> Option<FrameRect> {
        vertical
            .intersect(&self.placed)
            .map(|r| r.remap(&self.placed, &self.visible))
    }
}

/// Partes da tela em pé que os aplicativos (Instagram, TikTok, Shorts, Kwai)
/// cobrem com botões e textos — valem para os quatro, com folga.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialZone {
    /// Abas e nome do perfil, no alto.
    Topo,
    /// Legenda, nome, música e campo de comentário, embaixo.
    Base,
    /// Curtir, comentar, compartilhar, à direita.
    Botoes,
}

impl SocialZone {
    pub const ALL: [Self; 3] = [Self::Topo, Self::Base, Self::Botoes];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Topo => "Abas e perfil",
            Self::Base => "Legenda e música",
            Self::Botoes => "Botões",
        }
    }

    /// Onde fica, em frações do quadro em pé (1080×1920: topo 250 px, base
    /// 440 px, coluna de botões 150 px).
    pub const fn rect(self) -> FrameRect {
        match self {
            Self::Topo => FrameRect::new(0.0, 0.0, 1.0, 0.13),
            Self::Base => FrameRect::new(0.0, 0.77, 1.0, 0.23),
            Self::Botoes => FrameRect::new(0.86, 0.40, 0.14, 0.37),
        }
    }
}

/// O miolo livre da vertical: o que sobra fora das partes cobertas.
pub const SOCIAL_SAFE: FrameRect = FrameRect::new(0.0, 0.13, 0.86, 0.64);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vertical::VerticalPosition;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.002
    }

    #[test]
    fn modes_have_areas_or_grids() {
        assert_eq!(SafeAreaMode::EbuSmpte.areas(), Some((0.93, 0.90)));
        assert_eq!(SafeAreaMode::Classica.areas(), Some((0.90, 0.80)));
        assert_eq!(SafeAreaMode::Tercos.grid(), Some(3));
        assert!(SafeAreaMode::Desligada.areas().is_none());
        assert!(SafeAreaMode::Desligada.grid().is_none());
        assert!(!SafeAreaSettings::default().any());
    }

    #[test]
    fn crop_matches_the_mixer() {
        let project = VideoFormat::new(1920, 1080, 30, 1);
        let mut look = VerticalSettings {
            model: VerticalModel::Recorte,
            crop_center: 50,
            ..VerticalSettings::default()
        };
        let m = VerticalMapping::new(&project, &look);
        // 1080×1920 sai de uma fatia de 607,5 px de largura no meio.
        assert!(approx(m.visible.w, 607.5 / 1920.0));
        assert!(approx(m.visible.x, (1.0 - 607.5 / 1920.0) / 2.0));
        assert_eq!(m.placed, FrameRect::WHOLE);
        look.crop_center = 0;
        assert!(approx(VerticalMapping::new(&project, &look).visible.x, 0.0));
        look.crop_center = 100;
        let m = VerticalMapping::new(&project, &look);
        assert!(approx(m.visible.x + m.visible.w, 1.0));
    }

    #[test]
    fn band_sits_where_the_mixer_puts_it() {
        let project = VideoFormat::new(1920, 1080, 30, 1);
        let look = VerticalSettings {
            model: VerticalModel::FundoDesfocado,
            position: VerticalPosition::NoMeio,
            ..VerticalSettings::default()
        };
        let m = VerticalMapping::new(&project, &look);
        assert_eq!(m.visible, FrameRect::WHOLE);
        // Faixa de 608 px de altura, centralizada em 1920.
        assert!(approx(m.placed.h, 608.0 / 1920.0));
        assert!(approx(m.placed.y, 656.0 / 1920.0));
        // O topo e a base das redes ficam no fundo (fora do vídeo)...
        assert!(m.to_source(&SocialZone::Topo.rect()).is_none());
        assert!(m.to_source(&SocialZone::Base.rect()).is_none());
        // ...mas a coluna de botões cobre a direita do vídeo.
        let b = m.to_source(&SocialZone::Botoes.rect()).expect("cobre");
        assert!(approx(b.x, 0.86) && approx(b.x + b.w, 1.0));
        assert!(b.y > 0.0 && approx(b.y + b.h, 1.0));
    }

    #[test]
    fn crop_zones_land_inside_the_slice() {
        let project = VideoFormat::new(1920, 1080, 30, 1);
        let look = VerticalSettings {
            model: VerticalModel::Recorte,
            ..VerticalSettings::default()
        };
        let m = VerticalMapping::new(&project, &look);
        let top = m.to_source(&SocialZone::Topo.rect()).expect("no recorte");
        assert!(approx(top.x, m.visible.x) && approx(top.w, m.visible.w));
        assert!(approx(top.h, 0.13));
        let buttons = m.to_source(&SocialZone::Botoes.rect()).expect("no recorte");
        assert!(approx(buttons.x + buttons.w, m.visible.x + m.visible.w));
    }

    #[test]
    fn intersect_and_centered() {
        let a = FrameRect::centered(0.9);
        assert!(approx(a.x, 0.05) && approx(a.w, 0.9));
        let b = FrameRect::new(0.9, 0.9, 0.5, 0.5);
        let i = a.intersect(&b).expect("tocam");
        assert!(approx(i.w, 0.05) && approx(i.h, 0.05));
        assert!(a.intersect(&FrameRect::new(0.96, 0.0, 0.04, 1.0)).is_none());
    }

    #[test]
    fn settings_load_with_defaults() {
        let s: SafeAreaSettings = toml::from_str("mode = \"tercos\"").expect("toml");
        assert_eq!(s.mode, SafeAreaMode::Tercos);
        assert!(s.social_zones && !s.on_output && !s.vertical_guide);
    }
}
