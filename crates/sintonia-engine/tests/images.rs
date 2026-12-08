//! Fotos de qualquer tamanho e proporção viram entrada e overlay (exige GStreamer).

use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::settings::Settings;
use sintonia_engine::Engine;
use sintonia_media::testing;

fn wait_until(timeout: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn photos_with_other_aspect_ratios_open_as_input_and_overlay() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("sintonia-fotos-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut s = Settings {
        video: VideoFormat::new(1280, 720, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    let engine = Engine::new(s, None)?;
    // Retrato de celular, foto 4:3 grande, tamanhos ímpares, quase 16:9, bem estreita,
    // extensão em maiúsculas.
    let photos = [
        ("retrato.jpg", 1080, 1920),
        ("foto-4x3.jpg", 4032, 3024),
        ("impar.png", 1001, 667),
        ("quase.png", 1919, 1081),
        ("estreita.png", 333, 777),
        ("IMG_0001.JPG", 3000, 4000),
        ("quadrada.png", 500, 500),
    ];
    for (name, w, h) in photos {
        let path = dir.join(name);
        testing::write_test_image(&path, w, h, "ball")?;
        let id = engine
            .add_file_input(&path)
            .map_err(|e| anyhow::anyhow!("{name} ({w}x{h}) não abriu: {e}"))?;
        // Quadro no tamanho do projeto, com a foto no meio e bordas transparentes.
        let t0 = Instant::now();
        let ok = wait_until(Duration::from_secs(5), || engine.input_frame(id).is_some());
        let info = engine.inputs().into_iter().find(|i| i.id == id);
        eprintln!("{name}: quadro em {:?} ({ok})", t0.elapsed());
        assert!(
            ok,
            "{name}: sem quadro; estado {:?} vídeo {:?}; depois de +10 s: {}",
            info.as_ref().map(|i| i.state.clone()),
            info.as_ref().map(|i| i.has_video),
            wait_until(Duration::from_secs(10), || engine.input_frame(id).is_some())
        );
        let (_, frame) = engine.input_frame(id).expect("quadro");
        assert_eq!((frame.width(), frame.height()), (1280, 720), "{name}");
        let center = frame.pixel(640, 360).expect("pixel");
        assert!(
            center[3] >= 250,
            "{name}: o meio da foto deveria ser opaco ({center:?})"
        );
        // Retrato: as laterais ficam transparentes (no overlay mostram o vídeo de baixo).
        if w * 720 * 100 < h * 1280 * 95 {
            let side = frame.pixel(2, 360).expect("pixel");
            assert_eq!(side[3], 0, "{name}: borda deveria ser transparente");
        }
        // Como overlay: entra na camada 1 sem erro.
        engine.overlay_toggle_input(0, id)?;
        assert!(wait_until(Duration::from_secs(2), || engine
            .snapshot()
            .mixer
            .overlays[0]
            .input
            == Some(id)));
        engine.overlay_out(0)?;
        engine.remove_input(id)?;
    }
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}
