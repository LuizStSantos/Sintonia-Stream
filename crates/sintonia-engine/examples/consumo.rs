//! Mede o processador gasto pela engine, por thread (só Linux: lê `/proc`).
//!
//! Três "câmeras" ao vivo (barras de cor) no formato do projeto, uma no
//! Program e outra no Preview; depois liga a gravação (o mesmo encoder da
//! transmissão). Cada etapa mostra o total e as threads que mais gastam.
//!
//! ```text
//! cargo run --release -p sintonia-engine --example consumo -- 1920 1080 30
//! ```

use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use sintonia_core::VideoFormat;
use sintonia_core::capture::{AudioChoice, CaptureRequest, VideoChoice};
use sintonia_core::settings::Settings;
use sintonia_engine::Engine;

/// Tempo de CPU (em tiques) de cada thread do processo, pelo nome.
fn threads() -> HashMap<String, u64> {
    let mut out: HashMap<String, u64> = HashMap::new();
    let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
        return out;
    };
    for task in dir.flatten() {
        let Ok(stat) = std::fs::read_to_string(task.path().join("stat")) else {
            continue;
        };
        // pid (nome) estado ... utime(14) stime(15)
        let (Some(open), Some(close)) = (stat.find('('), stat.rfind(')')) else {
            continue;
        };
        let name = stat[open + 1..close].to_owned();
        let rest: Vec<&str> = stat[close + 2..].split(' ').collect();
        let tick = |i: usize| rest.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        // Campos 14 e 15 da linha; `rest` começa no campo 3.
        *out.entry(name).or_default() += tick(11) + tick(12);
    }
    out
}

fn measure(label: &str, seconds: u64) {
    let before = threads();
    let start = Instant::now();
    thread::sleep(Duration::from_secs(seconds));
    let after = threads();
    let wall = start.elapsed().as_secs_f64();
    let hz = 100.0;
    let mut rows: Vec<(String, f64)> = after
        .iter()
        .map(|(name, t)| {
            let used = t.saturating_sub(before.get(name).copied().unwrap_or(0));
            (name.clone(), used as f64 / hz / wall * 100.0)
        })
        .filter(|(_, pct)| *pct >= 0.5)
        .collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1));
    let total: f64 = rows.iter().map(|r| r.1).sum();
    println!("\n== {label}: {total:.0}% de um núcleo");
    for (name, pct) in rows.iter().take(14) {
        println!("  {pct:6.1}%  {name}");
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<u32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let (w, h, fps) = (
        args.first().copied().unwrap_or(1920),
        args.get(1).copied().unwrap_or(1080),
        args.get(2).copied().unwrap_or(30),
    );
    let mut settings = Settings {
        video: VideoFormat::new(w, h, fps, 1),
        ..Settings::default()
    };
    settings.audio.monitor.enabled = false;
    settings.recording.directory = std::env::temp_dir().join("sintonia-consumo");
    std::fs::create_dir_all(&settings.recording.directory)?;
    let engine = Engine::new(settings, None)?;
    measure("só a engine, sem entradas", 4);

    let mut cams = Vec::new();
    for n in 1..=3 {
        cams.push(engine.add_capture_input(&CaptureRequest {
            video: Some(VideoChoice::ColorBars),
            audio: AudioChoice::Tone,
            title: Some(format!("Câmera {n}")),
        })?);
    }
    thread::sleep(Duration::from_secs(2));
    engine.set_preview(cams.first().copied());
    engine.cut();
    engine.set_preview(cams.get(1).copied());
    measure("3 câmeras (1 no Program, 1 no Preview)", 8);

    engine.start_recording()?;
    thread::sleep(Duration::from_secs(1));
    measure("3 câmeras + gravação (encoder da transmissão)", 8);
    engine.stop_recording();
    thread::sleep(Duration::from_secs(2));
    if let Ok(dir) = std::fs::read_dir(std::env::temp_dir().join("sintonia-consumo")) {
        for f in dir.flatten() {
            let _ = std::fs::remove_file(f.path());
        }
    }
    Ok(())
}
