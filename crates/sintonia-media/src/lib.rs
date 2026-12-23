//! # sintonia-media
//!
//! Entradas de mídia baseadas em GStreamer: arquivos ([`FileInput`]) e fontes
//! ao vivo ([`CaptureInput`]: câmeras, Blackmagic, NDI, microfones, gerador,
//! tela, streams e o navegador embutido).
//!
//! Cada entrada roda em um **pipeline GStreamer independente** que decodifica,
//! converte para o formato do projeto (RGBA na resolução do projeto e áudio
//! f32 48 kHz estéreo) e publica os dados em um [`SourceHandle`] lido pelo
//! mixer. Pipelines independentes tornam trivial pausar, buscar (seek),
//! repetir (loop) e adicionar/remover entradas com a produção no ar.
//!
//! [`SourceHandle`]: sintonia_mixer::SourceHandle

mod branch;
pub mod browser;
mod camera;
mod capture;
mod devices;
mod error;
mod fields;
mod file_input;
mod util;

pub use browser::BrowserSpec;
pub use capture::{CaptureInput, LiveAudio, LiveSpec, LiveVideo};
pub use devices::{DeviceHandle, DeviceWatcher};
pub use error::{MediaError, MediaResult};
pub use file_input::{FileInput, detect_kind};

/// Elementos GStreamer necessários para as entradas.
pub const REQUIRED_ELEMENTS: &[&str] = &[
    "uridecodebin",
    "queue",
    "tee",
    "videoconvert",
    "videoscale",
    "videorate",
    "imagefreeze",
    // Fotos com outra proporção: bordas transparentes.
    "videobox",
    "capsfilter",
    "audioconvert",
    "audioresample",
    "appsink",
];

/// Inicializa o GStreamer (idempotente).
pub fn init() -> MediaResult<()> {
    gst::init().map_err(|e| MediaError::Init(e.to_string()))?;
    forward_gstreamer_log();
    register_bundled_plugins();
    tracing::info!(version = %gstreamer_version(), "GStreamer inicializado");
    Ok(())
}

/// Avisos e erros do GStreamer vão para o log do Sintonia (e para o arquivo de
/// log), para entender travamentos de placas, drivers e codecs. Quem definiu
/// `GST_DEBUG` continua com o nível que escolheu. No máximo 20 linhas por
/// segundo, para um aviso repetido não encher o disco.
fn forward_gstreamer_log() {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    if std::env::var_os("GST_DEBUG").is_none() {
        gst::log::set_default_threshold(gst::DebugLevel::Warning);
    }
    let window: Mutex<(Instant, u32)> = Mutex::new((Instant::now(), 0));
    gst::log::add_log_function(
        move |category, level, file, _function, line, _object, message| {
            if level > gst::DebugLevel::Warning {
                return;
            }
            {
                let Ok(mut w) = window.lock() else { return };
                if w.0.elapsed() >= Duration::from_secs(1) {
                    *w = (Instant::now(), 0);
                }
                w.1 += 1;
                if w.1 > 20 {
                    return;
                }
            }
            let text = message.get().map(|m| m.to_string()).unwrap_or_default();
            let place = format!(
                "{}:{line}",
                file.as_str().rsplit(['/', '\\']).next().unwrap_or("")
            );
            if level == gst::DebugLevel::Error {
                tracing::error!(target: "gstreamer", categoria = category.name(), local = %place, "{text}");
            } else {
                tracing::warn!(target: "gstreamer", categoria = category.name(), local = %place, "{text}");
            }
        },
    );
    gst::log::remove_default_log_function();
}

/// Pacotes portáteis (ex.: `.zip` do Windows) trazem os plugins do GStreamer
/// junto do executável, em `<pasta do executável>/lib/gstreamer-1.0`.
/// Registra essa pasta para que funcionem sem instalar o GStreamer.
fn register_bundled_plugins() {
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join("lib").join("gstreamer-1.0")))
    else {
        return;
    };
    if dir.is_dir() {
        let added = gst::Registry::get().scan_path(&dir);
        tracing::info!(path = %dir.display(), added, "plugins do GStreamer embutidos");
    }
}

/// Versão do runtime GStreamer carregado.
pub fn gstreamer_version() -> String {
    gst::version_string().to_string()
}

/// Tipos de captura e se o plugin do GStreamer existe neste computador
/// (rótulo para o Diagnóstico, disponível?). Blackmagic e NDI ainda dependem
/// do driver Desktop Video / do NDI Runtime para achar aparelhos.
pub fn capture_support() -> Vec<(&'static str, bool)> {
    let has = |names: &[&str]| names.iter().any(|n| gst::ElementFactory::find(n).is_some());
    let mut out = Vec::new();
    if cfg!(target_os = "windows") {
        out.push((
            "Câmeras USB e virtuais (Media Foundation)",
            has(&["mfvideosrc"]),
        ));
        out.push(("Câmeras e placas (Kernel Streaming)", has(&["ksvideosrc"])));
        out.push(("Câmeras virtuais (DirectShow)", has(&["dshowvideosrc"])));
        out.push((
            "Microfones e placas de som (WASAPI)",
            has(&["wasapi2src", "wasapisrc"]),
        ));
        out.push(("Interfaces de áudio (ASIO)", has(&["asiosrc"])));
    } else if cfg!(target_os = "macos") {
        out.push((
            "Câmeras USB e virtuais (AVFoundation)",
            has(&["avfvideosrc"]),
        ));
        out.push((
            "Microfones e placas de som (Core Audio)",
            has(&["osxaudiosrc"]),
        ));
    } else {
        out.push(("Câmeras USB e virtuais (V4L2)", has(&["v4l2src"])));
        out.push(("Câmeras (PipeWire)", has(&["pipewiresrc"])));
        out.push((
            "Microfones e placas de som (PulseAudio/PipeWire)",
            has(&["pulsesrc", "pipewiresrc"]),
        ));
    }
    out.push(("Blackmagic DeckLink", has(&["decklinkvideosrc"])));
    out.push(("NDI", has(&["ndisrc"])));
    out.push(("Webcams MJPEG", has(&["jpegdec"])));
    out
}

/// Lista os elementos (dentre `names`) que não estão instalados.
pub fn missing_elements(names: &[&str]) -> Vec<String> {
    names
        .iter()
        .filter(|name| gst::ElementFactory::find(name).is_none())
        .map(|name| (*name).to_owned())
        .collect()
}

#[cfg(feature = "test-utils")]
pub mod testing;
