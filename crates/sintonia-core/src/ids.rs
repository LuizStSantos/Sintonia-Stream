//! Identificadores únicos.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_INPUT_ID: AtomicU64 = AtomicU64::new(1);

/// Identificador único de uma entrada (input) durante a sessão.
///
/// O número exibido na interface ("1", "2", ...) é a posição na lista e pode
/// mudar quando entradas são removidas; o `InputId` nunca muda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InputId(u64);

impl InputId {
    /// Gera um novo identificador único.
    pub fn next() -> Self {
        Self(NEXT_INPUT_ID.fetch_add(1, Ordering::Relaxed))
    }

    /// Cria a partir de um valor bruto (útil em testes).
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Valor bruto.
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl fmt::Display for InputId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "input-{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_increasing() {
        let a = InputId::next();
        let b = InputId::next();
        assert_ne!(a, b);
        assert!(b > a);
    }
}
