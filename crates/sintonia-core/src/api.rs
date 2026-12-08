//! Configurações da API de controle remoto (HTTP, WebSocket e TCP no formato
//! do vMix). O servidor fica em `sintonia-api`; aqui só o que é salvo.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Porta padrão do HTTP/WebSocket (a mesma da API web do vMix).
pub const DEFAULT_HTTP_PORT: u16 = 8088;
/// Porta padrão do TCP no formato do vMix (Companion, Stream Deck).
pub const DEFAULT_TCP_PORT: u16 = 8099;

/// API de controle remoto. Vem desligada; ligada, aceita outros computadores
/// da rede local. A chave de transmissão nunca sai pela API.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiSettings {
    /// Liga o HTTP/WebSocket.
    pub enabled: bool,
    /// Porta do HTTP/WebSocket.
    pub port: u16,
    /// Senha (vazia = sem senha). Nunca aparece em log.
    pub password: String,
    /// TCP no formato do vMix (Companion/Stream Deck com o módulo do vMix).
    /// Esse protocolo não tem senha: só ligue em rede confiável.
    pub vmix_tcp: bool,
    /// Porta do TCP no formato do vMix.
    pub tcp_port: u16,
}

impl Default for ApiSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: DEFAULT_HTTP_PORT,
            password: String::new(),
            vmix_tcp: false,
            tcp_port: DEFAULT_TCP_PORT,
        }
    }
}

impl ApiSettings {
    /// Pede senha?
    pub fn has_password(&self) -> bool {
        !self.password.is_empty()
    }
}

impl fmt::Debug for ApiSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiSettings")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field(
                "password",
                &if self.has_password() {
                    "<oculta>"
                } else {
                    "<sem senha>"
                },
            )
            .field("vmix_tcp", &self.vmix_tcp)
            .field("tcp_port", &self.tcp_port)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_off_with_the_usual_ports_and_hides_the_password() {
        let mut api = ApiSettings::default();
        assert!(!api.enabled && !api.vmix_tcp);
        assert_eq!((api.port, api.tcp_port), (8088, 8099));
        api.password = "segredo-da-api".into();
        let shown = format!("{api:?}");
        assert!(!shown.contains("segredo-da-api"), "{shown}");
        assert!(shown.contains("<oculta>"));
    }
}
