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
mod gpu_screen;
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
pub use gpu_screen::VAR_INTERFACE;
use sintonia_engine::Engine;
use sintonia_engine::gpu::ScreenDevice;

/// Opções da janela principal. Com `gpu`, a janela desenha nessa placa (a
/// mesma do mixer); sem, no OpenGL.
pub fn native_options(
    icon: Option<egui::IconData>,
    gpu: Option<ScreenDevice>,
) -> eframe::NativeOptions {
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
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        // A repintura já segue o fps do projeto. Com vsync, no Windows, a troca de
        // quadros pode segurar a janela quando outra fica na frente (o Preview e o
        // Output pareciam parados com o navegador aberto por cima).
        glow_options: egui_glow_config(),
        ..Default::default()
    };
    if let Some(gpu) = gpu {
        options.renderer = eframe::Renderer::Wgpu;
        options.wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
            // Sem vsync, como no OpenGL (ver acima).
            surface: eframe::egui_wgpu::SurfaceConfig {
                present_mode: eframe::wgpu::PresentMode::AutoNoVsync,
                ..eframe::egui_wgpu::SurfaceConfig::HIGH_THROUGHPUT
            },
            wgpu_setup: eframe::egui_wgpu::WgpuSetup::Existing(
                eframe::egui_wgpu::WgpuSetupExisting {
                    instance: gpu.instance,
                    adapter: gpu.adapter,
                    device: gpu.device,
                    queue: gpu.queue,
                },
            ),
            ..Default::default()
        };
    }
    options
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

/// A janela não abriu (ou caiu).
#[derive(Debug)]
pub struct RunError {
    pub error: eframe::Error,
    /// Estava na placa de vídeo: vale reabrir no OpenGL ([`VAR_INTERFACE`]).
    pub on_gpu: bool,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for RunError {}

/// Abre a janela principal e bloqueia até ela ser fechada.
///
/// Antes de abrir, procura a placa da janela (Configurações → Placa de vídeo →
/// "Interface na placa de vídeo"): **espera** o driver, ainda sem janela. Sem
/// ela, ou com [`VAR_INTERFACE`]`=opengl`, a janela fica no OpenGL.
pub fn run(
    engine: Arc<Engine>,
    api: Arc<sintonia_api::ApiServer>,
    icon: Option<egui::IconData>,
    start: StartInfo,
) -> Result<(), RunError> {
    let gpu = if gpu_screen::forced_opengl() {
        tracing::info!("janela no OpenGL ({VAR_INTERFACE})");
        None
    } else {
        engine.open_screen_gpu()
    };
    let on_gpu = gpu.is_some();
    eframe::run_native(
        sintonia_engine::core::PRODUCT_NAME,
        native_options(icon, gpu),
        Box::new(move |cc| Ok(Box::new(SintoniaApp::new(cc, engine, api, start)))),
    )
    .map_err(|error| RunError { error, on_gpu })
}
