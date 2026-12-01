//! Diagnóstico: fluxo de áudio/vídeo de uma entrada ao vivo (gerador).
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::state::InputKind;
use sintonia_media::{CaptureInput, LiveAudio, LiveSpec, LiveVideo};

fn main() -> anyhow::Result<()> {
    sintonia_media::init()?;
    let video = std::env::args().nth(1).as_deref() != Some("so-audio");
    let input = CaptureInput::open(
        LiveSpec {
            kind: InputKind::Generator,
            title: "teste".into(),
            device: None,
            video: video.then_some(LiveVideo::ColorBars),
            audio: Some(LiveAudio::Tone),
        },
        VideoFormat::new(320, 180, 30, 1),
    )?;
    let ring = input.source_handle().audio;
    let t0 = Instant::now();
    let mut total = 0usize;
    while t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(200));
        let mut r = ring.lock();
        let mut block = vec![0.0f32; 480 * 2];
        let (mut n, mut peak) = (0usize, 0.0f32);
        while r.available_frames() > 480 + 2880 {
            n += r.pull(&mut block);
            peak = block.iter().fold(peak, |m, s| m.max(s.abs()));
        }
        total += n;
        let seq = input.thumbnail().map(|(s, _)| s).unwrap_or(0);
        println!(
            "{:>5} ms  +{n} áudio (total {total}) pico {peak:.3}  miniatura seq {seq}  {:?}",
            t0.elapsed().as_millis(),
            input.state()
        );
    }
    Ok(())
}
