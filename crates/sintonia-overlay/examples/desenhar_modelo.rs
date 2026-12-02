//! Desenha os modelos de exemplo em PNG (para conferir o visual sem abrir o app).
//!
//! `cargo run -p sintonia-overlay --example desenhar_modelo -- /tmp/saida`

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use sintonia_core::overlay::OverlaySettings;
use sintonia_overlay::{Phase, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir)?;
    let mut values = HashMap::new();
    values.insert("nome".to_owned(), "Ana Ribeiro".to_owned());
    values.insert(
        "cargo".to_owned(),
        "Secretária de Saúde · Campinas".to_owned(),
    );
    let mut r = Renderer::new(1920, 1080);
    for model in OverlaySettings::default().models {
        let frame = r.render_frame(
            &model,
            &values,
            Phase::Hold,
            Duration::ZERO,
            &chrono::Local::now(),
        );
        let path = dir.join(format!("modelo-{}.png", model.id));
        image::save_buffer(
            &path,
            frame.data(),
            1920,
            1080,
            image::ExtendedColorType::Rgba8,
        )?;
        println!("{}", path.display());
    }
    Ok(())
}
