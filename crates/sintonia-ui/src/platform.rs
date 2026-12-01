//! Integrações com o sistema operacional.

use std::path::Path;
use std::process::Command;

/// Abre uma pasta no gerenciador de arquivos do sistema.
pub(crate) fn open_folder(path: &Path) {
    let result = if cfg!(target_os = "windows") {
        Command::new("explorer").arg(path).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(path).spawn()
    } else {
        Command::new("xdg-open").arg(path).spawn()
    };
    if let Err(e) = result {
        tracing::warn!("não foi possível abrir a pasta {}: {e}", path.display());
    }
}

/// Extensões aceitas no diálogo "Adicionar Entrada".
pub(crate) const MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "mkv", "avi", "webm", "m4v", "mxf", "ts", "mts", "m2ts", "flv", "wmv", "mpg",
    "mpeg", "png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "webp", "mp3", "wav", "flac", "ogg",
    "opus", "m4a", "aac", "aif", "aiff",
];
