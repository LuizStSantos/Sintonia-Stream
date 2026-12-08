//! Linux: o libcef fica ao lado do executável, então ele procura lá primeiro
//! (rpath `$ORIGIN`). Windows (MSVC): embute o manifesto, sem o qual o
//! Chromium não reconhece o Windows 10/11.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "linux" {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
    if os == "windows" && env == "msvc" {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let manifesto = std::path::Path::new(&dir)
            .join("windows")
            .join("sintonia-navegador.exe.manifest");
        println!("cargo:rerun-if-changed={}", manifesto.display());
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifesto.display()
        );
    }
}
