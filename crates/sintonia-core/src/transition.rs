//! Tipos de transição entre Preview e Program.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Efeito de transição.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TransitionKind {
    /// Troca instantânea.
    Cut,
    /// Dissolve cruzado.
    #[default]
    Fade,
    /// Cortina da esquerda para a direita.
    Wipe,
    /// A nova imagem empurra a anterior para a esquerda.
    Slide,
    /// A nova imagem cresce a partir do centro.
    Zoom,
}

impl TransitionKind {
    /// Todas as transições, na ordem exibida na interface.
    pub const ALL: [Self; 5] = [Self::Cut, Self::Fade, Self::Wipe, Self::Slide, Self::Zoom];

    /// Nome exibido na interface.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Fade => "Fade",
            Self::Wipe => "Wipe",
            Self::Slide => "Slide",
            Self::Zoom => "Zoom",
        }
    }
}

impl fmt::Display for TransitionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Transição configurada (efeito + duração), como os botões 1-4 do vMix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionConfig {
    pub kind: TransitionKind,
    pub duration_ms: u32,
}

impl TransitionConfig {
    pub const fn new(kind: TransitionKind, duration_ms: u32) -> Self {
        Self { kind, duration_ms }
    }

    pub fn duration(&self) -> Duration {
        Duration::from_millis(u64::from(self.duration_ms))
    }
}

impl Default for TransitionConfig {
    fn default() -> Self {
        Self::new(TransitionKind::Fade, 500)
    }
}

/// O que o clique na caixa de uma entrada faz (Configurações da entrada →
/// Geral), como no vMix: por padrão põe no Preview; pode ir direto ao Output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickAction {
    #[default]
    Preview,
    /// Corte seco para o Output.
    Cut,
    /// Para o Output com a transição do Quick Play.
    QuickPlay,
    /// Para o Output com um efeito próprio desta entrada.
    Efeito(TransitionConfig),
    /// Liga/tira a entrada numa camada de overlay (1 a 4), como o botão da
    /// camada na caixa.
    Overlay(u8),
}

impl ClickAction {
    /// "Preview", "Cut", "Quick Play", "Wipe · 600 ms".
    pub fn label(self) -> String {
        match self {
            Self::Preview => "Preview".into(),
            Self::Cut => "Cut".into(),
            Self::QuickPlay => "Quick Play".into(),
            Self::Efeito(t) => format!("{} · {} ms", t.kind.label(), t.duration_ms),
            Self::Overlay(n) => format!("Overlay {n}"),
        }
    }

    /// O clique mexe no Output (direto ou numa camada de overlay), sem passar
    /// pelo Preview.
    pub fn goes_on_air(self) -> bool {
        self != Self::Preview
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;

    #[test]
    fn click_action_round_trips_in_toml() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Holder {
            clique: ClickAction,
        }
        for clique in [
            ClickAction::Preview,
            ClickAction::Cut,
            ClickAction::QuickPlay,
            ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 700)),
            ClickAction::Overlay(3),
        ] {
            let text = toml::to_string(&Holder { clique }).expect("serializa");
            let back: Holder = toml::from_str(&text).expect("lê");
            assert_eq!(back.clique, clique, "{text}");
        }
        assert_eq!(
            ClickAction::Efeito(TransitionConfig::new(TransitionKind::Wipe, 700)).label(),
            "Wipe · 700 ms"
        );
        assert!(!ClickAction::Preview.goes_on_air());
    }
}
