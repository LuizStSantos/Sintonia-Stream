//! API de controle remoto do Sintonia Stream: HTTP/JSON, WebSocket e, para o
//! Companion/Stream Deck e outros programas feitos para o vMix, as funções,
//! o XML e o TCP (porta 8099) no formato do vMix.
//!
//! - [`comando`]: o núcleo — os comandos em português e a execução na engine.
//! - [`estado`]: a foto do programa que vira o JSON (e o XML do vMix).
//! - [`vmix`]: só traduz o formato do vMix para o núcleo (removível; veja o
//!   `docs/adr/0004-api-controle-remoto.md`).
//! - [`ApiServer`]: segue `Settings::api` e atende as conexões em threads
//!   próprias; a interface só lê [`ApiServer::status`].
//!
//! Vem desligada. Ligada, aceita a rede local, com senha opcional. Nunca expõe
//! a chave de transmissão nem os endereços dos destinos.

pub mod comando;
pub mod estado;
mod http;
mod servidor;
pub mod vmix;
mod ws;

pub use comando::{COMANDOS, Comando};
pub use estado::Estado;
pub use servidor::{ApiServer, ApiStatus, LIMITE_HTTP, LIMITE_TCP};
