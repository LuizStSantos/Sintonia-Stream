//! Diagnóstico: imprime o estado de uma entrada em loop a cada 50 ms.
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_media::{FileInput, testing};

fn main() -> anyhow::Result<()> {
    gst::init()?;
    let dir = std::env::temp_dir().join("sintonia-depurar-loop");
    std::fs::create_dir_all(&dir)?;
    let clip = dir.join("loop.mkv");
    testing::write_test_clip(&clip, Duration::from_millis(400), 320, 240)?;
    let input = FileInput::open(&clip, VideoFormat::new(320, 180, 30, 1))?;
    input.set_looping(true);
    input.play();
    let t0 = Instant::now();
    let mut last = String::new();
    while t0.elapsed() < Duration::from_millis(2500) {
        let s = format!("{:?}", input.state());
        if s != last {
            println!("{:>5} ms  {s}", t0.elapsed().as_millis());
            last = s;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
