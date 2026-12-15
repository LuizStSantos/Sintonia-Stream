//! Script de build do executável.
//!
//! - Windows (build nativo ou cruzado a partir do Linux com MinGW): embute o
//!   ícone do Sintonia e os metadados de versão no `.exe`.
//! - macOS: o rpath do GStreamer.framework é configurado em `.cargo/config.toml`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/icons/sintonia.ico");

    // Verifica o sistema ALVO (não o da máquina que compila).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/sintonia.ico");
        res.set("ProductName", "Sintonia Stream");
        res.set(
            "FileDescription",
            "Sintonia Stream - produção de vídeo ao vivo",
        );
        res.set("CompanyName", "Sintonia");
        let author = std::env::var("CARGO_PKG_AUTHORS").unwrap_or_default();
        res.set("LegalCopyright", &format!("© {author}"));
        if let Err(e) = res.compile() {
            println!("cargo:warning=não foi possível embutir o ícone do Windows: {e}");
        }
    }
}
