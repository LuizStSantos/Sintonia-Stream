//! Loudness do master (ITU-R BS.1770-4): padrões, alvos e estado medido.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Padrão de loudness do master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LoudnessStandard {
    /// EBU R128: −23 LUFS, pico real −1 dBTP.
    EbuR128,
    /// ATSC A/85: −24 LKFS, pico real −2 dBTP.
    AtscA85,
    /// Plataformas de streaming: −16 LUFS, pico real −1 dBTP.
    #[default]
    Streaming,
    /// Alvo e pico definidos pelo usuário.
    Custom,
}

impl LoudnessStandard {
    pub const ALL: [Self; 4] = [Self::EbuR128, Self::AtscA85, Self::Streaming, Self::Custom];

    pub const fn label(self) -> &'static str {
        match self {
            Self::EbuR128 => "EBU R128",
            Self::AtscA85 => "ATSC A/85",
            Self::Streaming => "Streaming",
            Self::Custom => "Personalizado",
        }
    }

    /// Onde o padrão é usado.
    pub const fn usage(self) -> &'static str {
        match self {
            Self::EbuR128 => "TV na Europa / padrão broadcast",
            Self::AtscA85 => "TV nos EUA (padrão ATSC)",
            Self::Streaming => "YouTube, Twitch, Facebook, podcasts",
            Self::Custom => "Você escolhe alvo e pico",
        }
    }

    /// Unidade exibida (o ATSC usa "LKFS", numericamente igual a LUFS).
    pub const fn unit(self) -> &'static str {
        match self {
            Self::AtscA85 => "LKFS",
            _ => "LUFS",
        }
    }

    /// Alvo do padrão (`custom` só é usado em [`LoudnessStandard::Custom`]).
    pub fn target(self, custom: LoudnessTarget) -> LoudnessTarget {
        match self {
            Self::EbuR128 => LoudnessTarget::new(-23.0, -1.0, 1.0),
            Self::AtscA85 => LoudnessTarget::new(-24.0, -2.0, 2.0),
            Self::Streaming => LoudnessTarget::new(-16.0, -1.0, 1.0),
            Self::Custom => custom,
        }
    }
}

impl fmt::Display for LoudnessStandard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Alvo de loudness.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoudnessTarget {
    /// Loudness integrado desejado (LUFS).
    pub integrated_lufs: f32,
    /// Pico real máximo (dBTP).
    pub true_peak_dbtp: f32,
    /// Tolerância em LU para considerar "dentro do alvo".
    pub tolerance_lu: f32,
}

impl LoudnessTarget {
    pub const fn new(integrated_lufs: f32, true_peak_dbtp: f32, tolerance_lu: f32) -> Self {
        Self {
            integrated_lufs,
            true_peak_dbtp,
            tolerance_lu,
        }
    }
}

impl Default for LoudnessTarget {
    fn default() -> Self {
        Self::new(-14.0, -1.0, 1.0)
    }
}

/// O que fazer com o áudio do master.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LoudnessMode {
    /// Só mede; não altera o volume.
    Measure,
    /// Ajusta o ganho devagar até o alvo.
    #[default]
    Normalize,
    /// Normaliza e limita o pico abaixo do máximo.
    NormalizeAndLimit,
}

impl LoudnessMode {
    pub const ALL: [Self; 3] = [Self::Measure, Self::Normalize, Self::NormalizeAndLimit];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Measure => "Só medir",
            Self::Normalize => "Normalizar automaticamente",
            Self::NormalizeAndLimit => "Normalizar + limitador de pico real",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Measure => "Mostra LUFS, LRA e pico real no master; não mexe no volume.",
            Self::Normalize => {
                "Ajusta o ganho do master devagar (sem \"bombar\") até chegar ao alvo."
            }
            Self::NormalizeAndLimit => {
                "Igual ao anterior e ainda segura o pico abaixo do máximo (evita distorção no stream)."
            }
        }
    }

    pub fn normalizes(self) -> bool {
        !matches!(self, Self::Measure)
    }

    pub fn limits(self) -> bool {
        matches!(self, Self::NormalizeAndLimit)
    }
}

/// Configuração efetiva aplicada ao mixer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessConfig {
    pub standard: LoudnessStandard,
    pub target: LoudnessTarget,
    pub mode: LoudnessMode,
}

impl Default for LoudnessConfig {
    fn default() -> Self {
        let standard = LoudnessStandard::default();
        Self {
            standard,
            target: standard.target(LoudnessTarget::default()),
            mode: LoudnessMode::default(),
        }
    }
}

/// Estado medido do master (valores ausentes = ainda sem áudio suficiente).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LoudnessStatus {
    pub momentary: Option<f32>,
    pub short_term: Option<f32>,
    pub integrated: Option<f32>,
    /// Faixa de loudness (LRA), em LU.
    pub range_lu: Option<f32>,
    /// Maior pico real desde a última zerada (dBTP).
    pub true_peak_dbtp: Option<f32>,
    /// Ganho aplicado pela normalização (dB).
    pub gain_db: f32,
    /// Tempo de medição do integrado.
    pub measuring_for: Duration,
    pub config: Option<LoudnessConfig>,
}

impl LoudnessStatus {
    /// O integrado está dentro do alvo ± tolerância?
    pub fn in_target(&self) -> Option<bool> {
        let config = self.config?;
        let i = self.integrated?;
        Some((i - config.target.integrated_lufs).abs() <= config.target.tolerance_lu)
    }

    /// O pico real passou do máximo permitido?
    pub fn true_peak_over(&self) -> bool {
        match (self.config, self.true_peak_dbtp) {
            (Some(c), Some(tp)) => tp > c.target.true_peak_dbtp,
            _ => false,
        }
    }
}

/// Formata um valor em LUFS/dB com sinal de menos tipográfico ("−16,2").
pub fn format_db(value: Option<f32>) -> String {
    match value {
        Some(v) if v.is_finite() && v > -70.0 => {
            // Formato brasileiro: vírgula decimal e menos tipográfico.
            format!("{v:.1}").replace('-', "−").replace('.', ",")
        }
        _ => "−∞".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standards_have_expected_targets() {
        let custom = LoudnessTarget::new(-14.0, -1.0, 1.0);
        assert_eq!(
            LoudnessStandard::EbuR128.target(custom).integrated_lufs,
            -23.0
        );
        assert_eq!(
            LoudnessStandard::AtscA85.target(custom).integrated_lufs,
            -24.0
        );
        assert_eq!(
            LoudnessStandard::AtscA85.target(custom).true_peak_dbtp,
            -2.0
        );
        assert_eq!(
            LoudnessStandard::Streaming.target(custom).integrated_lufs,
            -16.0
        );
        assert_eq!(LoudnessStandard::Custom.target(custom), custom);
    }

    #[test]
    fn in_target_uses_tolerance() {
        let mut s = LoudnessStatus {
            integrated: Some(-16.6),
            config: Some(LoudnessConfig::default()),
            ..Default::default()
        };
        assert_eq!(s.in_target(), Some(true));
        s.integrated = Some(-18.0);
        assert_eq!(s.in_target(), Some(false));
        s.integrated = None;
        assert_eq!(s.in_target(), None);
    }

    #[test]
    fn formats_minus_sign() {
        assert_eq!(format_db(Some(-16.24)), "−16,2");
        assert_eq!(format_db(None), "−∞");
        assert_eq!(format_db(Some(f32::NEG_INFINITY)), "−∞");
    }
}
