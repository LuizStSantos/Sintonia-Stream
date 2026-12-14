//! # sintonia-overlay
//!
//! Overlays (grafismos) do Sintonia Stream, no modelo do composer do NoAr:
//!
//! - [`Renderer`]: desenha um modelo do Composer (texto, forma, imagem, relógio,
//!   letreiro, vídeo de outra entrada) num quadro RGBA transparente, com
//!   animações de entrada e saída;
//! - [`InputFeeds`]: o vídeo de cada entrada, pelo número, para as camadas
//!   Entrada (câmeras lado a lado num modelo);
//! - [`TitleInput`]: entrada do tipo Título (um modelo com seus textos), que vai
//!   para o Preview, o Output ou uma camada de overlay como qualquer entrada;
//! - [`StillRenderer`]: desenho parado para a tela do Composer, fora da UI;
//! - [`package`]: exportar/importar modelos (arquivo `.sintonia-modelo` com as
//!   imagens dentro), para levar o Composer para outro computador;
//! - [`system_font_families`]: as fontes instaladas no computador (busca em
//!   segundo plano), que os títulos podem usar além das embutidas;
//! - [`DataHub`]: fontes de dados (CSV/Google Sheets, RSS/Atom, JSON) com a linha
//!   selecionada de cada uma, que preenche os campos `{nome}` dos títulos.
//!
//! Não depende de GStreamer nem de egui.

pub mod data;
mod feeds;
mod fonts;
mod hub;
pub mod package;
mod render;
mod still;
mod title;

pub use feeds::InputFeeds;
pub use fonts::{scan_system_fonts, system_font_families, system_font_installed};
pub use hub::DataHub;
pub use render::{Phase, Renderer, clock_text, has_motion, in_duration, out_duration};
pub use still::StillRenderer;
pub use title::TitleInput;
