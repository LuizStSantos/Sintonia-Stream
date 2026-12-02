//! Sintonia Stream — ponto de entrada do aplicativo.

// Sem janela de console no Windows em builds de release.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use sintonia_core::settings::Settings;
use sintonia_engine::Engine;
use tracing_subscriber::EnvFilter;

/// Sintonia Stream: produção de vídeo ao vivo (Preview/Output, transições, stream e gravação).
#[derive(Debug, Parser)]
#[command(name = "sintonia-stream", version, about)]
struct Cli {
    /// Arquivos para abrir como entradas ao iniciar (pode repetir).
    #[arg(short, long = "input", value_name = "ARQUIVO")]
    inputs: Vec<PathBuf>,

    /// Coloca a entrada N no Preview ao iniciar.
    #[arg(long, value_name = "N")]
    preview: Option<usize>,

    /// Corta a entrada N para o Output ao iniciar.
    #[arg(long, value_name = "N")]
    program: Option<usize>,

    /// Preset para abrir ao iniciar (arquivo .sintonia).
    #[arg(long, value_name = "ARQUIVO")]
    preset: Option<PathBuf>,

    /// Arquivo de configurações alternativo (padrão: pasta de configuração do usuário).
    #[arg(long, value_name = "ARQUIVO")]
    settings: Option<PathBuf>,

    /// Filtro de log (ex.: "info", "debug", "sintonia_engine=trace"). Também via SINTONIA_LOG.
    #[arg(long, default_value = "info")]
    log: String,
}

fn init_logging(filter: &str) {
    let filter = std::env::var("SINTONIA_LOG").unwrap_or_else(|_| filter.to_owned());
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_new(&filter).unwrap_or_else(|_| EnvFilter::new("info")))
        .with_target(false)
        .init();
}

/// Mostra um erro fatal em uma caixa de diálogo (o usuário pode não ter um terminal).
fn fatal(message: &str) {
    eprintln!("erro: {message}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Sintonia Stream")
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    init_logging(&cli.log);
    tracing::info!(
        "{} {} ({} {})",
        sintonia_core::PRODUCT_NAME,
        sintonia_core::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    let settings_path = cli.settings.clone().or_else(Settings::default_path);
    let mut settings = settings_path
        .as_deref()
        .map(Settings::load_or_default)
        .unwrap_or_default();
    if let Some(path) = &settings_path {
        tracing::info!(path = %path.display(), "configurações");
    }

    // Preset: o pedido na linha de comando ou, se ligado, o último usado (só
    // quando não vieram arquivos na linha de comando).
    let preset = cli.preset.clone().or_else(|| {
        (settings.presets.open_last_on_start && cli.inputs.is_empty())
            .then(|| settings.presets.current.clone())
            .flatten()
            .filter(|p| p.exists())
    });
    // O formato de vídeo do preset vale já nesta abertura (mudar depois exige
    // reiniciar o motor).
    if let Some(project) = preset
        .as_deref()
        .and_then(|p| sintonia_core::preset::Preset::load(p).ok())
        .and_then(|p| p.project)
        && project.video.validate().is_ok()
    {
        settings.video = project.video;
    }

    let engine = match Engine::new(settings, settings_path) {
        Ok(engine) => Arc::new(engine),
        Err(e) => {
            fatal(&format!(
                "Não foi possível iniciar o motor de vídeo.\n\n{e}\n\n\
                 Verifique se o GStreamer 1.20+ (runtime) está instalado. \
                 Veja o README para instruções por sistema operacional."
            ));
            return ExitCode::FAILURE;
        }
    };

    // O resto do preset abre em segundo plano.
    if let Some(path) = preset {
        tracing::info!(path = %path.display(), "abrindo preset");
        engine.request_open_preset(&path);
    }

    for path in &cli.inputs {
        if let Err(e) = engine.add_file_input(path) {
            tracing::warn!(path = %path.display(), "entrada ignorada: {e}");
        }
    }
    if let Some(id) = cli.program.and_then(|n| engine.input_by_number(n)) {
        engine.cut_input(id);
    }
    if let Some(id) = cli.preview.and_then(|n| engine.input_by_number(n)) {
        engine.set_preview(Some(id));
    }

    let result = sintonia_ui::run(Arc::clone(&engine), sintonia_ui::theme::icone_janela());
    // Finaliza gravações/transmissões de forma limpa antes de sair.
    engine.shutdown();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            fatal(&format!("Falha na interface gráfica: {e}"));
            ExitCode::FAILURE
        }
    }
}
