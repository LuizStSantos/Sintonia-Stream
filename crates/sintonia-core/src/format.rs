//! Formatos de vídeo e áudio do projeto (resolução, taxa de quadros, taxa de amostragem).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

/// Formato de vídeo do projeto: todas as entradas são convertidas para ele
/// e todas as saídas o recebem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    /// Numerador da taxa de quadros (ex.: 30000 para 29,97).
    pub fps_num: u32,
    /// Denominador da taxa de quadros (ex.: 1001 para 29,97).
    pub fps_den: u32,
}

impl VideoFormat {
    pub const HD_720P30: Self = Self::new(1280, 720, 30, 1);
    pub const HD_720P60: Self = Self::new(1280, 720, 60, 1);
    pub const FHD_1080P25: Self = Self::new(1920, 1080, 25, 1);
    pub const FHD_1080P2997: Self = Self::new(1920, 1080, 30000, 1001);
    pub const FHD_1080P30: Self = Self::new(1920, 1080, 30, 1);
    pub const FHD_1080P60: Self = Self::new(1920, 1080, 60, 1);
    /// 2K (QHD).
    pub const QHD_1440P30: Self = Self::new(2560, 1440, 30, 1);
    pub const QHD_1440P60: Self = Self::new(2560, 1440, 60, 1);
    /// 4K (UHD).
    pub const UHD_2160P2997: Self = Self::new(3840, 2160, 30000, 1001);
    pub const UHD_2160P30: Self = Self::new(3840, 2160, 30, 1);
    pub const UHD_2160P60: Self = Self::new(3840, 2160, 60, 1);
    /// Projeto em pé (só redes sociais, sem a saída vertical extra).
    pub const VERTICAL_720X1280_30: Self = Self::new(720, 1280, 30, 1);
    pub const VERTICAL_1080X1920_30: Self = Self::new(1080, 1920, 30, 1);
    pub const VERTICAL_1080X1920_60: Self = Self::new(1080, 1920, 60, 1);

    /// Predefinições oferecidas na interface.
    pub const PRESETS: [Self; 14] = [
        Self::HD_720P30,
        Self::HD_720P60,
        Self::FHD_1080P25,
        Self::FHD_1080P2997,
        Self::FHD_1080P30,
        Self::FHD_1080P60,
        Self::QHD_1440P30,
        Self::QHD_1440P60,
        Self::UHD_2160P2997,
        Self::UHD_2160P30,
        Self::UHD_2160P60,
        Self::VERTICAL_720X1280_30,
        Self::VERTICAL_1080X1920_30,
        Self::VERTICAL_1080X1920_60,
    ];

    /// Em pé (mais alto que largo).
    pub const fn is_portrait(&self) -> bool {
        self.height > self.width
    }

    pub const fn new(width: u32, height: u32, fps_num: u32, fps_den: u32) -> Self {
        Self {
            width,
            height,
            fps_num,
            fps_den,
        }
    }

    /// Valida o formato (dimensões pares são exigidas pelos encoders 4:2:0).
    pub fn validate(&self) -> CoreResult<()> {
        if self.width == 0
            || self.height == 0
            || !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
        {
            return Err(CoreError::InvalidVideoFormat(format!(
                "resolução {}x{} deve ser par e maior que zero",
                self.width, self.height
            )));
        }
        if self.fps_num == 0 || self.fps_den == 0 {
            return Err(CoreError::InvalidVideoFormat(
                "taxa de quadros deve ser maior que zero".into(),
            ));
        }
        Ok(())
    }

    /// Quadros por segundo como número real.
    pub fn fps(&self) -> f64 {
        f64::from(self.fps_num) / f64::from(self.fps_den)
    }

    /// Duração de um quadro.
    pub fn frame_duration(&self) -> Duration {
        self.pts_of(1)
    }

    /// Instante de apresentação do quadro `index` (aritmética exata, sem deriva).
    pub fn pts_of(&self, index: u64) -> Duration {
        let nanos = u128::from(index) * 1_000_000_000u128 * u128::from(self.fps_den)
            / u128::from(self.fps_num.max(1));
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    }

    /// Tamanho em bytes de um quadro RGBA8.
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }

    /// Rótulo amigável (vírgula decimal), ex.: `1920x1080 29,97p`, `3840x2160 30p (4K)`,
    /// `1080x1920 30p (vertical)`.
    pub fn label(&self) -> String {
        let fps = self.fps();
        let base = if (fps - fps.round()).abs() < 0.001 {
            format!("{}x{} {}p", self.width, self.height, fps.round() as u32)
        } else {
            format!("{}x{} {:.2}p", self.width, self.height, fps).replace('.', ",")
        };
        let short = self.width.min(self.height);
        let tag = if self.is_portrait() {
            " (vertical)"
        } else if short >= 2160 {
            " (4K)"
        } else if short >= 1440 {
            " (2K)"
        } else {
            ""
        };
        format!("{base}{tag}")
    }
}

impl Default for VideoFormat {
    fn default() -> Self {
        Self::HD_720P30
    }
}

/// Formato de áudio interno: f32 intercalado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: usize,
}

/// Formato de áudio único usado em todo o pipeline interno.
pub const AUDIO_FORMAT: AudioFormat = AudioFormat {
    sample_rate: 48_000,
    channels: 2,
};

impl AudioFormat {
    /// Quantidade de amostras (por canal) acumuladas até o quadro `index`.
    fn samples_until(&self, video: &VideoFormat, index: u64) -> u64 {
        let total = u128::from(index) * u128::from(self.sample_rate) * u128::from(video.fps_den)
            / u128::from(video.fps_num.max(1));
        u64::try_from(total).unwrap_or(u64::MAX)
    }

    /// Amostras (por canal) que pertencem ao quadro `index`.
    ///
    /// Para taxas fracionárias (29,97) o valor alterna entre 1601 e 1602,
    /// garantindo que áudio e vídeo nunca derivem.
    pub fn samples_for_frame(&self, video: &VideoFormat, index: u64) -> usize {
        let a = self.samples_until(video, index);
        let b = self.samples_until(video, index + 1);
        usize::try_from(b - a).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_duration_30fps() {
        assert_eq!(
            VideoFormat::HD_720P30.frame_duration(),
            Duration::from_nanos(33_333_333)
        );
    }

    #[test]
    fn samples_per_frame_has_no_drift() {
        let v = VideoFormat::FHD_1080P2997;
        let total: usize = (0..30_000)
            .map(|i| AUDIO_FORMAT.samples_for_frame(&v, i))
            .sum();
        // 30000 quadros a 29,97 = 1001 s exatos = 48_048_000 amostras.
        assert_eq!(total, 48_048_000);
        assert_eq!(
            AUDIO_FORMAT.samples_for_frame(&VideoFormat::HD_720P30, 0),
            1600
        );
    }

    #[test]
    fn validation_rejects_odd_sizes() {
        assert!(VideoFormat::new(1279, 720, 30, 1).validate().is_err());
        assert!(VideoFormat::new(1280, 720, 0, 1).validate().is_err());
        assert!(VideoFormat::HD_720P30.validate().is_ok());
    }

    #[test]
    fn labels() {
        assert_eq!(VideoFormat::FHD_1080P30.label(), "1920x1080 30p");
        assert_eq!(VideoFormat::FHD_1080P2997.label(), "1920x1080 29,97p");
    }
}
