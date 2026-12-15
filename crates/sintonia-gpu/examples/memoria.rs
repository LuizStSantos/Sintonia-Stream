//! Memória do processo ao abrir a placa e testar várias vezes seguidas
//! (cada teste abre e fecha a placa, como o botão "Testar a placa").
//!
//! `cargo run --release -p sintonia-gpu --example memoria -- 20`

fn rss_mb() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|kb| kb.parse::<f64>().ok())
        })
        .map_or(0.0, |kb| kb / 1024.0)
}

fn blend(
    a: &sintonia_core::VideoFrame,
    b: &sintonia_core::VideoFrame,
    t: f32,
) -> sintonia_core::VideoFrame {
    sintonia_mixer::compose::blend(a, b, t)
}

fn main() {
    let rounds: u32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    println!("início: {:.0} MB", rss_mb());
    for i in 1..=rounds {
        let found = sintonia_gpu::scan();
        let Some(index) = (!found.adapters().is_empty()).then_some(0) else {
            println!("sem placa");
            return;
        };
        match found.open(index) {
            Ok(ctx) => match sintonia_gpu::self_test(&ctx, 1280, 720, 30, blend) {
                Ok(r) => println!(
                    "{i:>3}: {:.0} MB (placa {:.1} ms, diferença {})",
                    rss_mb(),
                    r.gpu_ms,
                    r.max_diff
                ),
                Err(e) => println!("{i:>3}: erro {e}"),
            },
            Err(e) => println!("{i:>3}: não abriu: {e}"),
        }
    }
}
