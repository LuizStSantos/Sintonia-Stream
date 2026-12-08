//! Sintonia Stream — ponto de entrada do aplicativo.

// Sem janela de console no Windows em builds de release.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use clap::Parser;
use sintonia_core::settings::Settings;
use sintonia_engine::Engine;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;

/// Quantos dias de log ficam guardados.
const LOG_DAYS: u64 = 14;
/// Existe enquanto o programa roda; sobrou ao abrir = a última vez não fechou normalmente.
const RUNNING_MARK: &str = "em-execucao.txt";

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

/// Log no terminal e num arquivo por dia em `logs_dir` ("sintonia-2026-12-07.log").
fn init_logging(filter: &str, logs_dir: Option<&Path>) -> Option<PathBuf> {
    let filter = std::env::var("SINTONIA_LOG").unwrap_or_else(|_| filter.to_owned());
    let filter = EnvFilter::try_new(&filter).unwrap_or_else(|_| EnvFilter::new("info"));
    let file = logs_dir.and_then(|dir| {
        fs::create_dir_all(dir).ok()?;
        remove_old_logs(dir);
        let path = dir.join(format!(
            "sintonia-{}.log",
            chrono::Local::now().format("%Y-%m-%d")
        ));
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        Some((path, file))
    });
    let terminal = tracing_subscriber::fmt::layer().with_target(false);
    let (path, file_layer) = match file {
        Some((path, file)) => (
            Some(path),
            Some(
                tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(Mutex::new(file)),
            ),
        ),
        None => (None, None),
    };
    tracing_subscriber::registry()
        .with(filter)
        .with(terminal)
        .with(file_layer)
        .init();
    path
}

/// Apaga logs e relatórios com mais de [`LOG_DAYS`] dias.
fn remove_old_logs(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let limit = std::time::Duration::from_secs(LOG_DAYS * 24 * 3600);
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > limit);
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.ends_with(".log") || n.starts_with("travamento-"));
        if old && ours {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Erro grave numa parte do programa: vai para o log e para um relatório
/// "travamento-….txt" na pasta dos logs (com o caminho do código até o erro).
fn install_crash_report(logs_dir: Option<PathBuf>) {
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current()
            .name()
            .unwrap_or("sem nome")
            .to_owned();
        tracing::error!(thread = %thread, "erro grave: {info}");
        let Some(dir) = &logs_dir else {
            return;
        };
        let now = chrono::Local::now();
        let path = dir.join(format!(
            "travamento-{}.txt",
            now.format("%Y-%m-%d %H-%M-%S")
        ));
        if let Ok(mut f) = fs::File::create(&path) {
            let _ = writeln!(
                f,
                "{} {} ({} {})\n{}\nThread: {thread}\n\n{info}\n\n{backtrace}",
                sintonia_core::PRODUCT_NAME,
                sintonia_core::VERSION,
                std::env::consts::OS,
                std::env::consts::ARCH,
                now.format("%d/%m/%Y %H:%M:%S"),
            );
            tracing::error!(arquivo = %path.display(), "relatório de travamento salvo");
        }
    }));
}

/// Marca "em execução": devolve se a última execução não fechou normalmente.
fn mark_running(logs_dir: Option<&Path>) -> bool {
    let Some(dir) = logs_dir else {
        return false;
    };
    let mark = dir.join(RUNNING_MARK);
    let crashed = mark.exists();
    if crashed {
        let since = fs::read_to_string(&mark).unwrap_or_default();
        tracing::warn!(
            "a última execução (aberta em {}) não fechou normalmente",
            since.trim()
        );
    }
    let _ = fs::write(
        &mark,
        chrono::Local::now().format("%d/%m/%Y %H:%M:%S").to_string(),
    );
    crashed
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

    let logs_dir = Settings::logs_dir();
    let log_file = init_logging(&cli.log, logs_dir.as_deref());
    install_crash_report(logs_dir.clone());
    let closed_unexpectedly = mark_running(logs_dir.as_deref());
    tracing::info!(
        "{} {} ({} {})",
        sintonia_core::PRODUCT_NAME,
        sintonia_core::VERSION,
        std::env::consts::OS,
        std::env::consts::ARCH
    );

    if let Some(path) = &log_file {
        tracing::info!(path = %path.display(), "log em arquivo");
    }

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

    // API de controle remoto: segue Configurações → API (vem desligada).
    let api = Arc::new(sintonia_api::ApiServer::start(Arc::clone(&engine)));
    let result = sintonia_ui::run(
        Arc::clone(&engine),
        Arc::clone(&api),
        sintonia_ui::theme::icone_janela(),
        sintonia_ui::StartInfo {
            logs_dir: logs_dir.clone(),
            closed_unexpectedly,
        },
    );
    // Fecha a API (ninguém manda comandos durante o fechamento) e finaliza
    // gravações/transmissões de forma limpa antes de sair.
    api.shutdown();
    engine.shutdown();
    tracing::info!("fechado normalmente");
    if let Some(dir) = &logs_dir {
        let _ = fs::remove_file(dir.join(RUNNING_MARK));
    }

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            fatal(&format!("Falha na interface gráfica: {e}"));
            ExitCode::FAILURE
        }
    }
}
