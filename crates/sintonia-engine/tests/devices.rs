//! Vários engines no mesmo processo (como nos testes, que rodam em paralelo):
//! cada um liga o monitor de dispositivos em segundo plano, lista as saídas
//! de áudio e procura os dispositivos de novo, abrindo e fechando ao mesmo
//! tempo, metade antes de o monitor terminar de ligar (no Windows isso
//! corrompia a memória dentro do GStreamer 1.28). Exige GStreamer.

use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::Settings;
use sintonia_engine::Engine;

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

fn settings() -> Settings {
    let mut s = Settings {
        video: VideoFormat::new(320, 180, 30, 1),
        ..Settings::default()
    };
    s.audio.monitor.enabled = false;
    s
}

#[test]
fn engines_open_and_close_device_monitors_together() -> anyhow::Result<()> {
    let threads: Vec<_> = (0..4)
        .map(|_| {
            thread::spawn(|| -> anyhow::Result<()> {
                for round in 0..4 {
                    let engine = Engine::new(settings(), None)?;
                    engine.add_capture_input(&CaptureRequest {
                        video: Some(VideoChoice::ColorBars),
                        audio: AudioChoice::Tone,
                        title: None,
                    })?;
                    // Metade fecha antes de o monitor terminar de ligar.
                    if round % 2 == 0 {
                        wait_until(Duration::from_secs(20), || engine.devices_ready());
                        let _ = engine.capture_devices();
                    }
                    let _ = engine.audio_output_devices();
                    engine.refresh_devices();
                    drop(engine);
                }
                Ok(())
            })
        })
        .collect();
    for t in threads {
        t.join()
            .map_err(|_| anyhow::anyhow!("uma thread entrou em pânico"))??;
    }
    Ok(())
}
