//! # sintonia-ui
//!
//! Interface gráfica do Sintonia Stream, inspirada no layout clássico de
//! switchers de produção ao vivo (como o vMix):
//!
//! ```text
//! ┌────────────── Preview ─────────────┬─ Transições ─┬────────────── Output ──────────────┐
//! │                                    │ Quick Play   │                                    │
//! │                                    │ Cut          │                                 ▌▌ │
//! │                                    │ 1 2 3 4      │                                    │
//! │ ⏮ ▶ 🔁 ──────⏺─────── 00:00:12     │ T-bar  FTB   │ ⏮ ▶ 🔁 ──────⏺─────── 00:00:12     │
//! ├────────────────────────────────────┴──────────────┴──────────────────────┬─────────────┤
//! │ [1 Entrada] [2 Entrada] [3 Entrada] ...                                  │ Mixer áudio │
//! ├──────────────────────────────────────────────────────────────────────────┴─────────────┤
//! │ Adicionar Entrada │ Gravar ⚙ │ Externa │ Transmitir ⚙ │ ...        FPS 30  Render 2 ms │
//! └────────────────────────────────────────────────────────────────────────────────────────┘
//! ```

mod app;
mod automation;
mod browser;
mod dialogs;
mod icons;
mod kit;
mod menu;
mod monitor_names;
mod overlay;
mod panels;
mod picker;
mod platform;
mod presets;
mod safe_areas;
mod screens;
mod shortcuts;
mod textures;
pub mod theme;
mod toasts;
mod widgets;

use std::sync::Arc;

pub use app::SintoniaApp;
use sintonia_engine::Engine;

/// Opções da janela principal.
pub fn native_options(icon: Option<egui::IconData>) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!(
            "{} {}",
            sintonia_engine::core::PRODUCT_NAME,
            sintonia_engine::core::VERSION
        ))
        .with_app_id("sintonia-stream")
        .with_inner_size([1600.0, 900.0])
        .with_min_inner_size([1100.0, 650.0])
        .with_drag_and_drop(true);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    eframe::NativeOptions {
        viewport,
        // A repintura já segue o fps do projeto. Com vsync, no Windows, a troca de
        // quadros pode segurar a janela quando outra fica na frente (o Preview e o
        // Output pareciam parados com o navegador aberto por cima).
        glow_options: egui_glow_config(),
        ..Default::default()
    }
}

fn egui_glow_config() -> eframe::egui_glow::GlowConfiguration {
    eframe::egui_glow::GlowConfiguration {
        vsync: false,
        ..Default::default()
    }
}

/// O que o executável sabe ao abrir e a interface precisa mostrar.
#[derive(Debug, Clone, Default)]
pub struct StartInfo {
    /// Pasta dos logs (Ajuda → Abrir pasta de logs).
    pub logs_dir: Option<std::path::PathBuf>,
    /// A última execução terminou sem fechar normalmente (travou ou foi derrubada).
    pub closed_unexpectedly: bool,
    /// Chamada quando a janela principal fecha (antes de liberar a interface).
    pub on_exit: Option<fn()>,
    /// Primeira vez neste computador (sem arquivo de configurações): pergunta
    /// o formato do projeto.
    pub first_run: bool,
    /// A interface liga quando o programa deve reabrir depois de fechar
    /// (formato do projeto trocado).
    pub relaunch: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Abre a janela principal e bloqueia até ela ser fechada.
pub fn run(
    engine: Arc<Engine>,
    api: Arc<sintonia_api::ApiServer>,
    icon: Option<egui::IconData>,
    start: StartInfo,
) -> eframe::Result<()> {
    eframe::run_native(
        sintonia_engine::core::PRODUCT_NAME,
        native_options(icon),
        Box::new(move |cc| Ok(Box::new(SintoniaApp::new(cc, engine, api, start)))),
    )
}
