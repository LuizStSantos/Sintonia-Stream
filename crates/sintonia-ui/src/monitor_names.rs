//! Nomes dos aparelhos ("DELL P2419H", "LG TV") para escolher o monitor da
//! Tela cheia. A janela (winit) só sabe o nome interno do sistema — no
//! Windows, `\\.\DISPLAY2`, a numeração que muda quando se pluga um cabo —;
//! no Windows os nomes de verdade vêm do `display-info`.

use std::collections::HashMap;

/// Nome do aparelho por nome do sistema (vazio onde não há como saber).
/// Consulta o driver de vídeo: chame fora da thread da interface.
#[cfg(windows)]
pub(crate) fn device_names() -> HashMap<String, String> {
    match display_info::DisplayInfo::all() {
        Ok(list) => list
            .into_iter()
            .filter(|d| useful(&d.friendly_name))
            .map(|d| (d.name, d.friendly_name.trim().to_owned()))
            .collect(),
        Err(e) => {
            tracing::warn!("não foi possível ler os nomes dos monitores: {e}");
            HashMap::new()
        }
    }
}

/// Fora do Windows o nome do sistema já diz algo ("HDMI-1", "DP-2").
#[cfg(not(windows))]
pub(crate) fn device_names() -> HashMap<String, String> {
    HashMap::new()
}

/// Nomes genéricos não ajudam a reconhecer o monitor.
#[cfg(any(windows, test))]
fn useful(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && !n.starts_with("Unknown Display") && !n.contains("PnP")
}

#[cfg(test)]
mod tests {
    use super::useful;

    #[test]
    fn generic_names_are_dropped() {
        assert!(useful("DELL P2419H"));
        assert!(useful("LG TV SSCR2"));
        assert!(!useful(""));
        assert!(!useful("Unknown Display 65537"));
        assert!(!useful("Generic PnP Monitor"));
        assert!(!useful("Monitor PnP genérico"));
    }
}
