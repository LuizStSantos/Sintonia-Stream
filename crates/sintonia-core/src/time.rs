//! Utilitários de tempo para exibição.

use std::time::Duration;

/// Formata como `HH:MM:SS`.
pub fn format_hms(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// Formata como `HH:MM:SS.cc` (centésimos), estilo contador de mídia.
pub fn format_hms_cs(d: Duration) -> String {
    format!("{}.{:02}", format_hms(d), d.subsec_millis() / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_hms(Duration::from_secs(3725)), "01:02:05");
        assert_eq!(format_hms_cs(Duration::from_millis(61_250)), "00:01:01.25");
    }
}
