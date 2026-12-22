//! Mede quanto custa desenhar um modelo com camadas Entrada (o que a thread do
//! título faz a cada quadro): duas câmeras lado a lado e uma imagem de fundo.
//!
//! `cargo run --release -p sintonia-overlay --example custo_modelo -- [quadros]`
//! (com `RAYON_NUM_THREADS=1` dá o custo total em um núcleo).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sintonia_core::overlay::{Animation, LayerKind, OverlayLayer, OverlayModel};
use sintonia_core::{FrameSlot, VideoFrame};
use sintonia_overlay::{InputFeeds, Phase, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let frames: u32 = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(120);
    let dir = std::env::temp_dir().join("sintonia-custo-modelo");
    std::fs::create_dir_all(&dir)?;
    let png = dir.join("fundo.png");
    let mut fundo = image::RgbaImage::new(1920, 1080);
    for (x, y, p) in fundo.enumerate_pixels_mut() {
        *p = image::Rgba([(x % 256) as u8, (y % 256) as u8, 90, 255]);
    }
    fundo.save(&png)?;

    let feeds = InputFeeds::new();
    let slots: Vec<Arc<FrameSlot>> = (0..2).map(|_| Arc::new(FrameSlot::new())).collect();
    feeds.set(slots.iter().map(|s| Some(Arc::clone(s))).collect());
    // Câmera de teste: grade fina (mostra serrilhado) e um círculo.
    let camera = |shade: u8| {
        let mut data = vec![0u8; 1920 * 1080 * 4];
        for (i, px) in data.chunks_exact_mut(4).enumerate() {
            let (x, y) = ((i % 1920) as i32, (i / 1920) as i32);
            let grid = x % 40 < 2 || y % 40 < 2;
            let (dx, dy) = (x - 960, y - 540);
            let disc = dx * dx + dy * dy < 300 * 300;
            let c = if grid {
                [255, 255, 255]
            } else if disc {
                [shade, 40, 200]
            } else {
                [30, (x / 8) as u8, (y / 5) as u8]
            };
            px.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        VideoFrame::new(1920, 1080, data).expect("quadro")
    };

    let fundo_layer = OverlayLayer {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
        image: Some(png),
        anim_in: Animation::None,
        ..OverlayLayer::new(1, LayerKind::Image)
    };
    let left = OverlayLayer {
        x: 4.0,
        y: 20.0,
        width: 44.0,
        height: 44.0 * 16.0 / 9.0 * 9.0 / 16.0,
        border: 0.4,
        input: 1,
        anim_in: Animation::None,
        ..OverlayLayer::new(2, LayerKind::Input)
    };
    let right = OverlayLayer {
        x: 52.0,
        input: 2,
        ..OverlayLayer::new(3, LayerKind::Input)
    };
    let right = OverlayLayer {
        y: left.y,
        width: left.width,
        height: left.height,
        border: left.border,
        anim_in: Animation::None,
        ..right
    };
    let only = std::env::var("SO").unwrap_or_default();
    let layers = match only.as_str() {
        "fundo" => vec![fundo_layer],
        "entradas" => vec![left, right],
        "nada" => vec![],
        _ => vec![fundo_layer, left, right],
    };
    let model = OverlayModel {
        layers,
        ..OverlayModel::default()
    };
    let mut renderer = Renderer::new(1920, 1080).with_feeds(Arc::clone(&feeds));
    let values = HashMap::new();
    let now = chrono::Local::now();
    let mut total = Duration::ZERO;
    for i in 0..frames {
        // Câmeras mandam quadro novo a cada desenho, como ao vivo.
        for (n, s) in slots.iter().enumerate() {
            s.publish(Arc::new(camera((i as u8).wrapping_add(n as u8 * 80))));
        }
        let t = Instant::now();
        let f = renderer.render_frame(&model, &values, Phase::Hold, Duration::ZERO, &now);
        if i >= 5 {
            total += t.elapsed();
        }
        if i + 1 == frames
            && let Ok(path) = std::env::var("SALVAR")
        {
            image::save_buffer(&path, f.data(), 1920, 1080, image::ExtendedColorType::Rgba8)?;
            println!("salvo: {path}");
        }
        std::hint::black_box(f);
    }
    let n = frames.saturating_sub(5).max(1);
    let ms = total.as_secs_f64() * 1000.0 / f64::from(n);
    println!("modelo 1080p (fundo + 2 entradas): {ms:.2} ms por quadro ({n} quadros)");
    println!("a 30 fps: {:.0}% de um núcleo", ms * 30.0 / 10.0);
    Ok(())
}
