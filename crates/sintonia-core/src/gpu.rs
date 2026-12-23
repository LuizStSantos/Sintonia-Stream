//! Placa de vídeo: qual o programa usa (Configurações → Placa de vídeo).
//!
//! Como o "Graphics Adapter" do vMix: automática (a mais forte; no notebook com
//! Intel e NVIDIA, a NVIDIA), uma placa escolhida pelo nome, ou só o
//! processador. Ver ADR 0006.

use serde::{Deserialize, Serialize};

/// Qual placa de vídeo o programa usa.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpuSettings {
    pub mode: GpuMode,
    /// Nome da placa escolhida (modo [`GpuMode::Chosen`]), como o sistema a
    /// chama ("NVIDIA GeForce GTX 1660 SUPER"). Se ela sumir (trocou de
    /// placa), vale a automática.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub adapter: String,
    /// A janela desenha na mesma placa do mixer e mostra o Preview e o Output
    /// direto dela (sem trazer as imagens de volta). Vale ao abrir o
    /// programa; desligado (ou se a placa não abrir), a janela usa o OpenGL.
    pub interface: bool,
}

impl Default for GpuSettings {
    fn default() -> Self {
        Self {
            mode: GpuMode::Automatic,
            adapter: String::new(),
            interface: true,
        }
    }
}

/// Como escolher a placa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuMode {
    /// A mais forte que houver (dedicada antes da integrada). Placa "por
    /// software" (sem placa de verdade) não conta: aí fica o processador.
    #[default]
    Automatic,
    /// A placa de [`GpuSettings::adapter`].
    Chosen,
    /// Nada na placa de vídeo: tudo no processador.
    Processor,
}

impl GpuSettings {
    /// Placa escolhida pelo nome.
    pub fn chosen(name: impl Into<String>) -> Self {
        Self {
            mode: GpuMode::Chosen,
            adapter: name.into(),
            ..Self::default()
        }
    }

    /// Tudo no processador.
    pub fn processor() -> Self {
        Self {
            mode: GpuMode::Processor,
            ..Self::default()
        }
    }

    /// A mesma placa (o modo e o nome), qualquer que seja o resto.
    pub fn same_adapter(&self, other: &Self) -> bool {
        self.mode == other.mode && self.adapter == other.adapter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_automatic_and_round_trips() {
        let s = GpuSettings::default();
        assert_eq!(s.mode, GpuMode::Automatic);
        assert!(s.interface, "a janela vai para a placa por padrão");
        let no_interface = GpuSettings {
            interface: false,
            ..GpuSettings::default()
        };
        assert!(no_interface.same_adapter(&GpuSettings::default()));
        assert!(!GpuSettings::processor().same_adapter(&GpuSettings::default()));
        for s in [
            GpuSettings::default(),
            GpuSettings::chosen("NVIDIA GeForce GTX 1660 SUPER"),
            GpuSettings::processor(),
            no_interface,
        ] {
            let text = toml::to_string(&s).expect("serializa");
            let back: GpuSettings = toml::from_str(&text).expect("lê");
            assert_eq!(back, s);
        }
        // Arquivo antigo, sem a seção: automática.
        let old: GpuSettings = toml::from_str("").expect("lê vazio");
        assert_eq!(old, GpuSettings::default());
        // Arquivo da versão anterior (sem `interface`): a janela vai para a placa.
        let old: GpuSettings = toml::from_str("mode = \"processor\"").expect("lê");
        assert!(old.interface);
    }
}
