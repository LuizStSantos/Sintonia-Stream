//! Compatibilidade com o vMix: funções (`/api?Function=…` e `FUNCTION` no
//! TCP), o XML de estado e o TCP da porta 8099 (Companion/Stream Deck).
//!
//! Esta pasta **só traduz**: as funções do vMix viram [`Comando`]s da API
//! própria e o XML sai do mesmo [`Estado`]. Para deixar só a API própria,
//! apague esta pasta e siga o passo a passo do
//! `docs/adr/0004-api-controle-remoto.md` ("Como deixar só a API própria").
//!
//! [`Estado`]: crate::estado::Estado

mod funcoes;
pub(crate) mod tcp;
mod xml;

pub use funcoes::{FUNCOES, comando};
pub use xml::{tally, xml, xmltext};

use sintonia_core::InputId;
use sintonia_engine::Engine;

use crate::comando::{Comando, Entrada};

/// Versão que respondemos no formato do vMix (os clientes conferem o número).
pub const VERSAO_VMIX: &str = "27.0.0.0";

/// Resposta do vMix a uma função que deu certo (HTTP).
pub const OK_HTTP: &str = "Function completed successfully.";

/// Prefixo das chaves no formato GUID que o vMix usa (`key="…"`).
const PREFIXO_CHAVE: &str = "00000000-0000-4000-8000-";

/// Chave da entrada no formato do vMix (um GUID fixo por entrada).
pub fn chave(id: InputId) -> String {
    format!("{PREFIXO_CHAVE}{:012x}", id.raw())
}

/// `Input=` do vMix: número, chave (GUID) ou nome.
pub fn entrada(texto: &str) -> Option<Entrada> {
    let t = texto.trim();
    if let Some(hex) = t.to_ascii_lowercase().strip_prefix(PREFIXO_CHAVE)
        && let Ok(raw) = u64::from_str_radix(hex, 16)
    {
        return Some(Entrada::Chave(InputId::from_raw(raw)));
    }
    Entrada::ler(t)
}

/// Executa uma função do vMix. `param` acha o parâmetro sem diferenciar
/// maiúsculas (`Input`, `input`…).
pub fn executar(
    engine: &Engine,
    funcao: &str,
    param: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let comando = comando(funcao, param)?;
    // `SelectedIndex` (posição do campo) só dá para resolver com o título.
    if let Comando::Texto {
        entrada,
        campo,
        valor,
    } = &comando
        && campo.is_empty()
    {
        let indice: usize = param("SelectedIndex")
            .and_then(|i| i.trim().parse().ok())
            .ok_or("SetText precisa de SelectedName ou SelectedIndex")?;
        let id = match entrada {
            Some(e) => e.achar(engine)?,
            None => engine
                .mixer_status()
                .preview
                .ok_or("sem entrada (e nada no Preview)")?,
        };
        let campos = engine.title_fields(id).ok_or("a entrada não é um título")?;
        let nome = campos
            .fields
            .get(indice)
            .ok_or_else(|| format!("o título não tem o campo {indice}"))?
            .clone();
        return Comando::Texto {
            entrada: Some(Entrada::Chave(id)),
            campo: nome,
            valor: valor.clone(),
        }
        .executar(engine);
    }
    comando.executar(engine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vmix_key_goes_back_to_the_same_input() {
        let id = InputId::from_raw(42);
        let k = chave(id);
        assert_eq!(k, "00000000-0000-4000-8000-00000000002a");
        assert_eq!(entrada(&k), Some(Entrada::Chave(id)));
        assert_eq!(entrada(&k.to_uppercase()), Some(Entrada::Chave(id)));
        assert_eq!(entrada("3"), Some(Entrada::Numero(3)));
        assert_eq!(entrada("Câmera"), Some(Entrada::Nome("Câmera".into())));
    }
}
