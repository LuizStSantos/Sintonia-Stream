//! Diagnóstico: consome o áudio de uma entrada em tempo real e mostra quantas
//! amostras reais chegam a cada 250 ms (48 kHz = 12000 por janela).
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("arquivo");
    sintonia_media::init()?;
    let input = sintonia_media::FileInput::open(
        std::path::Path::new(&path),
        sintonia_core::VideoFormat::HD_720P30,
    )?;
    input.play();
    let h = input.source_handle();
    let t0 = Instant::now();
    let mut buf = vec![0f32; 1600 * 2];
    let (mut real, mut next) = (0usize, Duration::from_millis(250));
    while t0.elapsed() < Duration::from_secs(6) {
        real += h.audio.lock().pull(&mut buf);
        std::thread::sleep(Duration::from_millis(33));
        if t0.elapsed() >= next {
            println!(
                "{:>4.2}s reais={real:>6} disponível={:>6} pos={:?} estado={:?}",
                t0.elapsed().as_secs_f32(),
                h.audio.lock().available_frames(),
                input.position(),
                input.state()
            );
            real = 0;
            next += Duration::from_millis(250);
        }
    }
    Ok(())
}
