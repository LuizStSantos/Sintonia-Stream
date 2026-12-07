//! Categorias de entradas (como no vMix): 6 cores — vermelho, verde, laranja,
//! roxo, ciano e azul — com um nome opcional. Cada entrada pode ter uma; os
//! botões das cores, à esquerda das entradas, mostram só as daquela categoria.

use serde::{Deserialize, Serialize};

/// Quantas categorias existem.
pub const CATEGORY_COUNT: usize = 6;

/// Nome de cada cor (usado quando a categoria não tem nome).
pub const CATEGORY_COLORS: [&str; CATEGORY_COUNT] =
    ["Vermelho", "Verde", "Laranja", "Roxo", "Ciano", "Azul"];

/// Nomes que o operador deu às categorias (vazio = o nome da cor).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CategorySettings {
    pub names: [String; CATEGORY_COUNT],
}

impl CategorySettings {
    /// Nome para mostrar: o dado pelo operador, ou o da cor.
    pub fn label(&self, index: usize) -> String {
        match self.names.get(index).map(|n| n.trim()) {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => CATEGORY_COLORS
                .get(index)
                .map_or_else(|| format!("Categoria {}", index + 1), |c| (*c).to_owned()),
        }
    }

    /// Categoria pelo nome dado ou pelo nome da cor (sem diferenciar maiúsculas).
    pub fn find(&self, name: &str) -> Option<usize> {
        let wanted = name.trim().to_lowercase();
        (0..CATEGORY_COUNT).find(|&i| {
            self.label(i).to_lowercase() == wanted || CATEGORY_COLORS[i].to_lowercase() == wanted
        })
    }
}

/// Categoria válida (0–5) ou nenhuma.
pub fn valid_category(category: Option<u8>) -> Option<u8> {
    category.filter(|c| usize::from(*c) < CATEGORY_COUNT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fall_back_to_the_color() {
        let mut c = CategorySettings::default();
        assert_eq!(c.label(0), "Vermelho");
        c.names[0] = "  Câmeras ".into();
        assert_eq!(c.label(0), "Câmeras");
        assert_eq!(c.label(5), "Azul");
        assert_eq!(c.find("câmeras"), Some(0));
        assert_eq!(c.find("vermelho"), Some(0));
        assert_eq!(c.find("AZUL"), Some(5));
        assert_eq!(c.find("outra"), None);
        assert_eq!(valid_category(Some(5)), Some(5));
        assert_eq!(valid_category(Some(6)), None);
    }

    #[test]
    fn old_files_without_categories_load() {
        let c: CategorySettings = toml::from_str("").expect("ler");
        assert_eq!(c, CategorySettings::default());
        let c: CategorySettings =
            toml::from_str("names = [\"Câmeras\", \"\", \"\", \"\", \"\", \"VTs\"]").expect("ler");
        assert_eq!(c.label(5), "VTs");
    }
}
