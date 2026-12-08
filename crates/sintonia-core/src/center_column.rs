//! Coluna central (entre o Preview e o Output): quais botões aparecem e os
//! relógios, cada um no seu fuso. Só muda a tela — os atalhos de teclado e a
//! API continuam valendo para o que estiver escondido.

use std::str::FromStr;

use chrono::{DateTime, Local, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::automation::timezone_label;

/// Quantos relógios cabem na coluna.
pub const MAX_CLOCKS: usize = 4;

/// O que aparece na coluna central, de cima para baixo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CenterColumn {
    pub quick_play: bool,
    pub cut: bool,
    /// Botões de transição 1–4.
    pub transitions: [bool; 4],
    pub ftb: bool,
    /// Fileira OVERLAY 1–4.
    pub overlays: bool,
    /// Relógios (de cima para baixo), entre o Overlay e a T-bar.
    pub clocks: Vec<ColumnClock>,
    /// T-bar e a linha de estado ("Pronto", "Transição Fade: 40%").
    pub tbar: bool,
}

impl Default for CenterColumn {
    fn default() -> Self {
        Self {
            quick_play: true,
            cut: true,
            transitions: [true; 4],
            ftb: true,
            overlays: true,
            clocks: Vec::new(),
            tbar: true,
        }
    }
}

/// Um relógio na coluna central.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColumnClock {
    /// Nome embaixo da hora (vazio = o nome do fuso).
    pub name: String,
    /// Fuso IANA ("America/Sao_Paulo", "Europe/Lisbon"); vazio = o do computador.
    pub timezone: String,
    /// Mostrar os segundos.
    pub seconds: bool,
}

impl Default for ColumnClock {
    fn default() -> Self {
        Self {
            name: String::new(),
            timezone: "America/Sao_Paulo".into(),
            seconds: true,
        }
    }
}

impl ColumnClock {
    /// O nome que aparece: o digitado ou o do fuso, curto ("Brasília", "Lisboa").
    pub fn label(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        let tz = self.timezone.trim();
        if tz.is_empty() {
            return "Computador".into();
        }
        let full = timezone_label(tz);
        let short = full.split(" (").next().unwrap_or(&full);
        // Fuso digitado fora da lista: a última parte ("America/Recife" → "Recife").
        short.rsplit('/').next().unwrap_or(short).replace('_', " ")
    }

    /// A hora em `now` no fuso do relógio ("14:05:09" ou "14:05"). Fuso
    /// inválido ou vazio: a hora do computador.
    pub fn time_text(&self, now: DateTime<Utc>) -> String {
        let fmt = if self.seconds { "%H:%M:%S" } else { "%H:%M" };
        match Tz::from_str(self.timezone.trim()) {
            Ok(tz) => now.with_timezone(&tz).format(fmt).to_string(),
            Err(_) => now.with_timezone(&Local).format(fmt).to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn clock_shows_the_hour_of_its_timezone() {
        // 8 de dezembro, 15:04:05 UTC: Brasília (UTC−3) e Lisboa (UTC+0).
        let now = Utc
            .with_ymd_and_hms(2026, 12, 8, 15, 4, 5)
            .single()
            .expect("data");
        let sp = ColumnClock::default();
        assert_eq!(sp.time_text(now), "12:04:05");
        assert_eq!(sp.label(), "Brasília");
        let lisboa = ColumnClock {
            name: String::new(),
            timezone: "Europe/Lisbon".into(),
            seconds: false,
        };
        assert_eq!(lisboa.time_text(now), "15:04");
        assert_eq!(lisboa.label(), "Lisboa");
        // Horário de verão: Nova York em julho é UTC−4.
        let julho = Utc
            .with_ymd_and_hms(2026, 7, 1, 15, 0, 0)
            .single()
            .expect("data");
        let ny = ColumnClock {
            name: "Estúdio NY".into(),
            timezone: "America/New_York".into(),
            seconds: false,
        };
        assert_eq!(ny.time_text(julho), "11:00");
        assert_eq!(ny.label(), "Estúdio NY");
        let fora_da_lista = ColumnClock {
            timezone: "America/Recife".into(),
            ..ColumnClock::default()
        };
        assert_eq!(fora_da_lista.label(), "Recife");
        let computador = ColumnClock {
            timezone: String::new(),
            ..ColumnClock::default()
        };
        assert_eq!(computador.label(), "Computador");
        assert_eq!(computador.time_text(now).len(), 8);
    }

    #[test]
    fn old_settings_without_the_column_show_everything() {
        let c: CenterColumn = toml::from_str("").expect("toml");
        assert_eq!(c, CenterColumn::default());
        assert!(c.quick_play && c.cut && c.ftb && c.overlays && c.tbar);
        assert!(c.clocks.is_empty());
        let c: CenterColumn = toml::from_str(
            "cut = false\n[[clocks]]\nname = \"Lisboa\"\ntimezone = \"Europe/Lisbon\"\n",
        )
        .expect("toml");
        assert!(!c.cut && c.quick_play);
        assert_eq!(c.clocks.len(), 1);
        assert!(c.clocks[0].seconds);
    }
}
