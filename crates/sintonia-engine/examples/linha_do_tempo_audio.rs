//! Diagnóstico: mostra, a cada 250 ms, o nível do master desde a abertura.
//! Uso: cargo run -p sintonia-engine --example linha_do_tempo_audio -- <arquivo>
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("arquivo");
    let mut s = sintonia_core::settings::Settings::default();
    s.audio.monitor.enabled = std::env::var("MONITOR").is_ok();
    let t0 = Instant::now();
    let engine = sintonia_engine::Engine::new(s, None)?;
    let id = engine.add_file_input(std::path::Path::new(&path))?;
    engine.cut_input(id);
    while t0.elapsed() < Duration::from_secs(5) {
        let st = engine.mixer_status();
        let info = &engine.inputs()[0];
        println!(
            "{:>5.2}s master={:.3} entrada={:.3} estado={:?} I={:?} ganho={:+.1}",
            t0.elapsed().as_secs_f32(),
            st.master_levels[0],
            info.levels[0],
            info.state,
            st.loudness.integrated,
            st.loudness.gain_db
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}
